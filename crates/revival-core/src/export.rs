//! Export every member of a movie to ordinary files plus `manifest.csv`.
//!
//! Layout under the output directory, per cast library `<lib>`:
//! `bitmaps/<lib>/NNNN_name.png`, `text/<lib>/...txt` (UTF-8),
//! `sounds/<lib>/...wav`, `palettes/<lib>/...act`, and
//! `original/<lib>/...<ext>` for original media files kept by Director.
//! Every name comes from the file and is passed through
//! [`safe_file_stem`]; existing files are never overwritten, and an output
//! directory that already holds a `manifest.csv` is refused up front.
//!
//! Media linked to external files (with a [`LinkContext`]) go under
//! `linked/`, mirroring where they were found next to the movie (sounds as
//! WAV, videos as H.264 MP4, images copied), with `linked/map.json` mapping
//! each recorded path to its output (or `null` when it was not found).

use crate::bitmap::{self, Image};
use crate::cast::{self, Member, MemberKind};
use crate::error::{Error, Result};
use crate::linked::{self, Resolved};
use crate::paths::safe_file_stem;
use crate::riff::Movie;
use crate::text::Encoding;
use crate::video::VideoConverter;
use crate::{media, sound, text};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Where a movie lives, for its linked files.
#[derive(Debug, Clone)]
pub struct LinkContext {
    /// The folder the movie was in (a projector's folder for its movies).
    pub movie_dir: PathBuf,
    /// The project's top folder: linked files are looked for from
    /// `movie_dir` up to here, never above.
    pub root: PathBuf,
    /// Converts linked video; `None` leaves videos unconverted (noted).
    pub video: Option<VideoConverter>,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Text encoding; `None` uses the platform default (see [`text`]).
    pub encoding: Option<&'static Encoding>,
    /// Look for and export linked files; `None` only reports their paths.
    pub linked: Option<LinkContext>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub library: String,
    pub member: u32,
    pub kind: String,
    pub name: String,
    /// Main output, relative to the output directory, with `/` separators.
    pub file: Option<String>,
    /// Original media file kept by Director, if exported.
    pub original: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bpp: Option<u8>,
    pub reg: Option<(i16, i16)>,
    /// `exported`, `unsupported`, `skipped` or `failed`.
    pub status: &'static str,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub rows: Vec<Row>,
    pub exported: usize,
    pub unsupported: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// Quote a CSV field when needed, and defuse spreadsheet formulas: a field
/// starting with `=`, `+`, `-`, `@`, tab or CR gets a leading `'`.
pub fn csv_field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains([',', '"', '\n', '\r']) || s.starts_with('\'') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

fn write_new(out: &Path, rel: &str, bytes: &[u8]) -> std::result::Result<(), String> {
    let path = out.join(rel);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{rel} exists; not overwritten"),
            _ => format!("{rel}: {e}"),
        })?;
    f.write_all(bytes).map_err(|e| format!("{rel}: {e}"))
}

fn png_rgb(img: &Image) -> std::result::Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, img.width, img.height);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let rgb: Vec<u8> = img
        .rgba
        .chunks(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&rgb).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    Ok(buf)
}

enum Outcome {
    Exported(String),
    /// Exported, with a note for the manifest.
    ExportedWithNote(String, String),
    Unsupported(String),
    Skipped(String),
}

/// A linked file's output and manifest note, or why it was not exported.
type LinkedResult = std::result::Result<(String, String), String>;

/// What every member export needs from the movie and the caller.
struct Ctx<'c, 'a> {
    movie: &'c Movie<'a>,
    members: &'c [Member<'a>],
    opts: &'c Options,
    out: &'c Path,
    /// Linked files already exported (several members may share one).
    linked_done: RefCell<HashMap<PathBuf, LinkedResult>>,
    /// Recorded path -> output, for `linked/map.json`.
    linked_map: RefCell<Vec<(String, Option<String>)>>,
}

/// Extensions handled as linked sounds, videos and images.
const SOUND_EXT: &[&str] = &["aif", "aiff", "aifc", "wav"];
const VIDEO_EXT: &[&str] = &["mov", "qt", "avi", "mp4", "m4v", "mpg", "mpeg", "dv"];
const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp"];

/// The member has its media inside the movie (so a linked path is history).
fn embedded(m: &Member) -> bool {
    match m.kind {
        MemberKind::Bitmap => m.child(b"BITD").is_some(),
        MemberKind::Sound => m.child(b"sndH").is_some() || m.child(b"snd ").is_some(),
        _ => m.child(b"STXT").is_some(),
    }
}

/// `linked/<path relative to the root>`, each component made safe, with
/// the extension replaced by `ext`.
pub(crate) fn linked_rel(root: &Path, found: &Path, ext: &str) -> Option<String> {
    let rel = found.strip_prefix(root).ok()?;
    let mut parts: Vec<String> = rel
        .components()
        .map(|c| safe_file_stem(&c.as_os_str().to_string_lossy()))
        .collect();
    let last = parts.pop()?;
    let stem = Path::new(&last).file_stem()?.to_string_lossy().into_owned();
    parts.push(format!("{stem}.{ext}"));
    Some(format!("linked/{}", parts.join("/")))
}

/// Export the external file a member links to. Ok((output, note)) or the
/// reason it could not be exported.
fn export_linked_file(
    ctx: &Ctx,
    link: &LinkContext,
    found: &Path,
) -> std::result::Result<(String, String), String> {
    let root = link.root.canonicalize().map_err(|e| e.to_string())?;
    let shown = found
        .strip_prefix(&root)
        .map_or_else(|_| found.display().to_string(), |r| r.display().to_string());
    let ext = found
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let bad = |why: String| format!("linked file {shown}: {why}");
    if SOUND_EXT.contains(&ext.as_str()) {
        let bytes = std::fs::read(found).map_err(|e| bad(e.to_string()))?;
        let wav = if ext == "wav" {
            if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
                return Err(bad("not a WAV file".into()));
            }
            bytes
        } else {
            sound::aiff_to_wav(&bytes).map_err(|e| bad(e.to_string()))?
        };
        let rel =
            linked_rel(&root, found, "wav").ok_or_else(|| bad("outside the project".into()))?;
        write_new(ctx.out, &rel, &wav)?;
        Ok((rel, format!("linked {shown}")))
    } else if VIDEO_EXT.contains(&ext.as_str()) {
        let Some(video) = &link.video else {
            return Err(bad("video not converted: ffmpeg was not found".into()));
        };
        let rel =
            linked_rel(&root, found, "mp4").ok_or_else(|| bad("outside the project".into()))?;
        video
            .convert(found, &ctx.out.join(&rel))
            .map_err(|e| bad(text::for_terminal(&e.to_string(), 300)))?;
        Ok((rel, format!("linked {shown}, converted to H.264 MP4")))
    } else if IMAGE_EXT.contains(&ext.as_str()) {
        let bytes = std::fs::read(found).map_err(|e| bad(e.to_string()))?;
        let rel =
            linked_rel(&root, found, &ext).ok_or_else(|| bad("outside the project".into()))?;
        write_new(ctx.out, &rel, &bytes)?;
        Ok((rel, format!("linked {shown}")))
    } else {
        Err(bad(format!("files of type .{ext} are not exported")))
    }
}

/// A member whose media is in an external file.
fn export_linked(ctx: &Ctx, recorded: &str) -> std::result::Result<Outcome, String> {
    let Some(link) = &ctx.opts.linked else {
        return Ok(Outcome::Unsupported(format!(
            "linked external file: {recorded}"
        )));
    };
    let shown = text::for_terminal(recorded, 300);
    let result = match linked::resolve(recorded, &link.movie_dir, &link.root) {
        Resolved::Missing => Err(format!("linked file not found next to the movie: {shown}")),
        Resolved::Ambiguous(list) => Err(format!(
            "linked file {shown} matches {} files; none was chosen",
            list.len()
        )),
        Resolved::Found(found) => {
            let done = ctx.linked_done.borrow().get(&found).cloned();
            match done {
                Some(r) => r,
                None => {
                    let r = export_linked_file(ctx, link, &found);
                    ctx.linked_done.borrow_mut().insert(found, r.clone());
                    r
                }
            }
        }
    };
    {
        // several members may record the same file: one map entry each
        let mut map = ctx.linked_map.borrow_mut();
        if !map.iter().any(|(r, _)| r == recorded) {
            map.push((
                recorded.to_owned(),
                result.as_ref().ok().map(|(rel, _)| rel.clone()),
            ));
        }
    }
    Ok(match result {
        Ok((rel, note)) => Outcome::ExportedWithNote(rel, note),
        Err(why) => Outcome::Unsupported(why),
    })
}

fn export_member(
    ctx: &Ctx,
    m: &Member,
    dir: &str,
    stem: &str,
    row: &mut Row,
) -> std::result::Result<Outcome, String> {
    if let Some(recorded) = &m.linked_file
        && !embedded(m)
    {
        return export_linked(ctx, recorded);
    }
    let (movie, members, opts, out) = (ctx.movie, ctx.members, ctx.opts, ctx.out);
    let unsupported = |e: Error| match e {
        Error::Unsupported(why) => Ok(Outcome::Unsupported(why)),
        other => Err(other.to_string()),
    };
    match m.kind {
        MemberKind::Bitmap => {
            if let Ok(info) = bitmap::BitmapInfo::parse_for(m) {
                row.width = Some(info.width);
                row.height = Some(info.height);
                row.bpp = Some(info.bpp);
                row.reg = Some((info.reg_x, info.reg_y));
            }
            if m.child(b"BITD").is_none() {
                if row.width.unwrap_or(0) == 0 || row.height.unwrap_or(0) == 0 {
                    return Ok(Outcome::Skipped("empty bitmap (0x0)".into()));
                }
                return Ok(Outcome::Unsupported(match &m.linked_file {
                    Some(path) => format!("linked external file: {path}"),
                    None => "no pixel data in the movie".into(),
                }));
            }
            match bitmap::decode(movie, members, m) {
                Ok(img) => {
                    let rel = format!("bitmaps/{dir}/{stem}.png");
                    write_new(out, &rel, &png_rgb(&img)?)?;
                    Ok(Outcome::Exported(rel))
                }
                Err(e) => unsupported(e),
            }
        }
        _ if m.child(b"STXT").is_some() => match text::field_text(movie, m, opts.encoding) {
            Ok(t) => {
                let rel = format!("text/{dir}/{stem}.txt");
                write_new(out, &rel, t.as_bytes())?;
                Ok(Outcome::Exported(rel))
            }
            Err(e) => unsupported(e),
        },
        MemberKind::Sound if m.child(b"sndH").is_some() => match sound::decode(movie, m) {
            Ok(pcm) => {
                let rel = format!("sounds/{dir}/{stem}.wav");
                write_new(out, &rel, &sound::to_wav(&pcm).map_err(|e| e.to_string())?)?;
                row.note = format!(
                    "{} Hz, {}-bit, {} channel(s)",
                    pcm.rate, pcm.bits, pcm.channels
                );
                Ok(Outcome::Exported(rel))
            }
            Err(e) => unsupported(e),
        },
        MemberKind::Palette => match m.child(b"CLUT") {
            Some(id) => {
                let colours =
                    bitmap::read_clut(movie.chunk(id as usize).map_err(|e| e.to_string())?);
                let mut act: Vec<u8> = colours.iter().take(256).flatten().copied().collect();
                act.resize(768, 0);
                let rel = format!("palettes/{dir}/{stem}.act");
                write_new(out, &rel, &act)?;
                Ok(Outcome::Exported(rel))
            }
            None => Ok(Outcome::Unsupported("palette without CLUT data".into())),
        },
        MemberKind::Script => Ok(Outcome::Skipped(
            "Lingo script: decompiled separately by ProjectorRays".into(),
        )),
        MemberKind::Unparsed => Ok(Outcome::Unsupported(
            "cast member header could not be parsed".into(),
        )),
        other => Ok(Outcome::Unsupported(format!(
            "{other:?} members are not exported yet"
        ))),
    }
}

/// Export every member of an uncompressed movie or cast into `out`.
pub fn export_movie(data: &[u8], out: &Path, opts: &Options) -> Result<Report> {
    if out.join("manifest.csv").exists() {
        return Err(Error::Unsupported(format!(
            "{} already holds an export (manifest.csv); choose an empty directory",
            out.display()
        )));
    }
    let movie = Movie::parse(data)?;
    let members = cast::members(&movie)?;
    let libraries = cast::library_names(&movie)?;
    let ctx = Ctx {
        movie: &movie,
        members: &members,
        opts,
        out,
        linked_done: RefCell::new(HashMap::new()),
        linked_map: RefCell::new(Vec::new()),
    };
    let mut report = Report::default();
    for m in &members {
        let library = libraries
            .get(m.library)
            .cloned()
            .unwrap_or_else(|| format!("Cast {}", m.library + 1));
        let dir = safe_file_stem(&library);
        let stem = if m.name.is_empty() {
            format!("{:04}", m.number)
        } else {
            safe_file_stem(&format!("{:04}_{}", m.number, m.name))
        };
        let mut row = Row {
            library,
            member: m.number,
            kind: format!("{:?}", m.kind).to_lowercase(),
            name: m.name.clone(),
            ..Row::default()
        };
        match export_member(&ctx, m, &dir, &stem, &mut row) {
            Ok(Outcome::Exported(rel)) => {
                row.file = Some(rel);
                row.status = "exported";
            }
            Ok(Outcome::ExportedWithNote(rel, note)) => {
                row.file = Some(rel);
                row.status = "exported";
                row.note = note;
            }
            Ok(Outcome::Unsupported(why)) => {
                row.status = "unsupported";
                row.note = why;
            }
            Ok(Outcome::Skipped(why)) => {
                row.status = "skipped";
                row.note = why;
            }
            Err(why) => {
                row.status = "failed";
                row.note = why;
            }
        }
        match media::original(&movie, m) {
            Ok(Some(bytes)) => {
                let rel = format!("original/{dir}/{stem}.{}", media::sniff(bytes).extension());
                match write_new(out, &rel, bytes) {
                    Ok(()) => row.original = Some(rel),
                    Err(why) => {
                        row.status = "failed";
                        row.note = why;
                    }
                }
                if row.status == "unsupported" {
                    row.status = "exported";
                    row.note = format!("original file only ({})", row.note);
                }
            }
            Ok(None) => {}
            Err(e) => {
                row.status = "failed";
                row.note = e.to_string();
            }
        }
        match row.status {
            "exported" => report.exported += 1,
            "unsupported" => report.unsupported += 1,
            "skipped" => report.skipped += 1,
            _ => report.failed += 1,
        }
        report.rows.push(row);
    }
    let mut csv = String::from(
        "cast,member,type,name,file,original,width,height,bpp,regX,regY,status,note\n",
    );
    let opt = |v: Option<String>| v.unwrap_or_default();
    for r in &report.rows {
        let fields = [
            csv_field(&r.library),
            r.member.to_string(),
            r.kind.clone(),
            csv_field(&r.name),
            csv_field(&opt(r.file.clone())),
            csv_field(&opt(r.original.clone())),
            opt(r.width.map(|v| v.to_string())),
            opt(r.height.map(|v| v.to_string())),
            opt(r.bpp.map(|v| v.to_string())),
            opt(r.reg.map(|v| v.0.to_string())),
            opt(r.reg.map(|v| v.1.to_string())),
            r.status.to_owned(),
            csv_field(&r.note),
        ];
        csv.push_str(&fields.join(","));
        csv.push('\n');
    }
    let map = ctx.linked_map.into_inner();
    if !map.is_empty() {
        let entries: Vec<String> = map
            .iter()
            .map(|(recorded, rel)| {
                format!(
                    "  {}: {}",
                    crate::viewer::json_string(recorded),
                    rel.as_deref()
                        .map_or_else(|| "null".to_owned(), crate::viewer::json_string)
                )
            })
            .collect();
        let json = format!("{{\n{}\n}}\n", entries.join(",\n"));
        write_new(out, "linked/map.json", json.as_bytes()).map_err(Error::Malformed)?;
    }
    write_new(out, "manifest.csv", csv.as_bytes()).map_err(Error::Malformed)?;
    Ok(report)
}
