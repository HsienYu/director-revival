//! The playable layout of a project (`<export>/play/`): its movies side by
//! side under their own names, as on the original disc (movies open each
//! other by name), its linked media at their original relative places
//! (sounds as WAV, video as MP4, hard-linked to the exported files where
//! possible, to save space), and `links.json`:
//!
//! ```json
//! { "start": "Menu.dir", "movies": ["Menu.dir", ...],
//!   "links": { "data/sons/x.aif": { "url": "DATA/SONS/x.wav", "kind": "sound" },
//!              "data/videos/y.mov": { "url": "DATA/VIDEOS/y.mp4", "kind": "video",
//!                                     "duration_ticks": 4413, "width": 384, "height": 288 } } }
//! ```
//!
//! Link keys are the original path relative to the project, normalised
//! with [`link_key`]; a player matches a recorded path by its longest tail.

use crate::error::Result;
use crate::linked::{self, Resolved};
use crate::paths::safe_file_stem;
use crate::viewer::json_string;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A relative path as a link key: components split on `/` or `\`, each
/// lower case, NFC, without an ISO 9660 `;1` suffix, joined with `/`.
/// `None` for empty, `.`, `..` or NUL components and absolute paths.
pub fn link_key(rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\0'))
    {
        return None;
    }
    Some(
        parts
            .iter()
            .map(|p| linked::key(p))
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// What a player needs to know about a video before it has loaded it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mp4Info {
    /// Director ticks (1/60 s).
    pub duration_ticks: u32,
    pub width: u32,
    pub height: u32,
}

/// The boxes directly inside `data`: (type, body). Stops at the first box
/// whose size does not fit.
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= data.len() {
        let size32 = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        let kind = [data[at + 4], data[at + 5], data[at + 6], data[at + 7]];
        let (header, size) = match size32 {
            0 => (8usize, data.len() - at),
            1 => {
                let Some(b) = data.get(at + 8..at + 16) else {
                    break;
                };
                let Ok(s) = usize::try_from(u64::from_be_bytes(b.try_into().unwrap_or_default()))
                else {
                    break;
                };
                (16, s)
            }
            s => (8, s as usize),
        };
        if size < header {
            break;
        }
        let Some(end) = at.checked_add(size).filter(|e| *e <= data.len()) else {
            break;
        };
        out.push((kind, &data[at + header..end]));
        at = end;
    }
    out
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Duration and frame size of an MP4/QuickTime file, from `moov/mvhd` and
/// the first `trak/tkhd` with a picture.
pub fn mp4_info(data: &[u8]) -> Option<Mp4Info> {
    let moov = boxes(data).into_iter().find(|(k, _)| k == b"moov")?.1;
    let inner = boxes(moov);
    let mvhd = inner.iter().find(|(k, _)| k == b"mvhd")?.1;
    let (timescale, duration) = match mvhd.first()? {
        0 => (be32(mvhd, 12)?, u64::from(be32(mvhd, 16)?)),
        1 => (be32(mvhd, 20)?, be64(mvhd, 24)?),
        _ => return None,
    };
    if timescale == 0 {
        return None;
    }
    let ticks = u32::try_from(duration.checked_mul(60)? / u64::from(timescale)).ok()?;
    let (mut width, mut height) = (0, 0);
    for (k, trak) in &inner {
        if k != b"trak" {
            continue;
        }
        if let Some((_, tkhd)) = boxes(trak).into_iter().find(|(k, _)| k == b"tkhd") {
            let off = if tkhd.first() == Some(&1) { 88 } else { 76 };
            let (w, h) = (be32(tkhd, off)? >> 16, be32(tkhd, off + 4)? >> 16);
            if w > 0 && h > 0 {
                (width, height) = (w, h);
                break;
            }
        }
    }
    (width > 0 && height > 0).then_some(Mp4Info {
        duration_ticks: ticks,
        width,
        height,
    })
}

/// One exported movie of a project, for the playable layout.
#[derive(Debug, Clone)]
pub struct PlayMovie {
    /// The movie file as found in the project (its folder anchors links).
    pub source: PathBuf,
    /// Its path in `play/`, relative, with `/`.
    pub rel: String,
    /// The playable copy written by the export.
    pub copy: PathBuf,
    /// The export folder of this movie (holds `linked/`).
    pub export_dir: PathBuf,
}

/// Link `from` to `to` (hard link, else copy); `to` must not exist.
fn place(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::hard_link(from, to).is_err() {
        let mut src = std::fs::File::open(from)?;
        let mut dst = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)?;
        std::io::copy(&mut src, &mut dst)?;
    }
    Ok(())
}

/// Each component of a relative path through [`safe_file_stem`].
fn safe_rel(rel: &Path) -> String {
    rel.components()
        .map(|c| safe_file_stem(&c.as_os_str().to_string_lossy()))
        .collect::<Vec<_>>()
        .join("/")
}

struct Entry {
    url: String,
    kind: &'static str,
    info: Option<Mp4Info>,
}

/// Write `<out_dir>/play/` for `movies` of the project at `root`, starting
/// with `start` (a `rel` of one of them). Linked files that were not
/// exported are left out (the player reports them missing).
pub fn build(out_dir: &Path, root: &Path, movies: &[PlayMovie], start: &str) -> Result<PathBuf> {
    let play = out_dir.join("play");
    std::fs::create_dir_all(&play)?;
    let root = root.canonicalize()?;
    let mut names = Vec::new();
    for m in movies {
        place(&m.copy, &play.join(&m.rel))?;
        names.push(m.rel.clone());
    }
    let mut links: BTreeMap<String, Entry> = BTreeMap::new();
    for m in movies {
        let Ok(bytes) = std::fs::read(&m.copy) else {
            continue;
        };
        let Ok(movie) = crate::riff::Movie::parse(&bytes) else {
            continue;
        };
        let Ok(members) = crate::cast::members(&movie) else {
            continue;
        };
        let movie_dir = m.source.parent().unwrap_or(&root);
        for mem in members {
            let Some(recorded) = &mem.linked_file else {
                continue;
            };
            let Resolved::Found(found) = linked::resolve(recorded, movie_dir, &root) else {
                continue;
            };
            let Ok(original) = found.strip_prefix(&root) else {
                continue;
            };
            let Some(key) = link_key(&original.to_string_lossy()) else {
                continue;
            };
            if links.contains_key(&key) {
                continue;
            }
            for (ext, kind) in [
                ("wav", "sound"),
                ("mp4", "video"),
                ("png", "image"),
                ("jpg", "image"),
                ("gif", "image"),
            ] {
                let Some(exported) = crate::export::linked_rel(&root, &found, ext) else {
                    continue;
                };
                let file = m.export_dir.join(&exported);
                if !file.is_file() {
                    continue;
                }
                let url = exported.trim_start_matches("linked/").to_owned();
                let dest = play.join(&url);
                if !dest.exists() {
                    place(&file, &dest)?;
                }
                let info = if kind == "video" {
                    std::fs::read(&file).ok().and_then(|b| mp4_info(&b))
                } else {
                    None
                };
                links.insert(key.clone(), Entry { url, kind, info });
                break;
            }
        }
    }
    let mut json = String::from("{\n");
    json.push_str(&format!("  \"start\": {},\n", json_string(start)));
    let list: Vec<String> = names.iter().map(|n| json_string(n)).collect();
    json.push_str(&format!("  \"movies\": [{}],\n", list.join(", ")));
    json.push_str("  \"links\": {");
    let entries: Vec<String> = links
        .iter()
        .map(|(k, e)| {
            let mut s = format!(
                "\n    {}: {{ \"url\": {}, \"kind\": {}",
                json_string(k),
                json_string(&e.url),
                json_string(e.kind)
            );
            if let Some(i) = e.info {
                s.push_str(&format!(
                    ", \"duration_ticks\": {}, \"width\": {}, \"height\": {}",
                    i.duration_ticks, i.width, i.height
                ));
            }
            s.push_str(" }");
            s
        })
        .collect();
    json.push_str(&entries.join(","));
    json.push_str("\n  }\n}\n");
    std::fs::write(play.join("links.json"), json)?;
    Ok(play)
}

/// The playable path of a movie found at `source` under `root`.
pub fn movie_rel(root: &Path, source: &Path) -> Option<String> {
    let rel = source
        .canonicalize()
        .ok()?
        .strip_prefix(root.canonicalize().ok()?)
        .ok()?
        .to_path_buf();
    Some(safe_rel(&rel))
}
