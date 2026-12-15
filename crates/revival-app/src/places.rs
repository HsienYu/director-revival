//! Where the app writes exports, and which paths it agrees to open.

use revival_core::paths::safe_file_stem;
use std::path::{Path, PathBuf};

/// Create and return a fresh folder for an export of `title` under `root`:
/// `root/<title>`, then `root/<title> (2)`, ... The name is made safe with
/// [`safe_file_stem`], and an existing folder is never reused (the folder is
/// created atomically, so two exports cannot share one).
pub fn allocate_output(root: &Path, title: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    let stem = safe_file_stem(title);
    for n in 1..10_000u32 {
        let name = if n == 1 {
            stem.clone()
        } else {
            format!("{stem} ({n})")
        };
        let candidate = root.join(name);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other(format!(
        "no free folder name for {stem} in {}",
        root.display()
    )))
}

/// True if `path` exists and, with every symlink and `..` resolved, lies
/// inside `export` (or is it).
pub fn is_inside(export: &Path, path: &Path) -> bool {
    match (export.canonicalize(), path.canonicalize()) {
        (Ok(root), Ok(p)) => p.starts_with(root),
        _ => false,
    }
}

/// Decode one percent-encoded path segment; `None` if an escape is invalid,
/// the result is not UTF-8, or it contains a separator or NUL.
pub(crate) fn decode_segment(seg: &str) -> Option<String> {
    let bytes = seg.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    if s.is_empty() || s == "." || s == ".." || s.contains(['/', '\\', '\0']) {
        return None;
    }
    Some(s)
}

/// Map a `revival://` URL path, `/<export index>/<percent-encoded relative
/// path>`, to a regular file inside that export. Anything else (`..` in any
/// encoding, encoded separators, empty segments, unknown exports, symlinks
/// leading out, directories) gives `None`.
pub fn resolve_served(exports: &[PathBuf], uri_path: &str) -> Option<PathBuf> {
    let rest = uri_path.strip_prefix('/')?;
    let (index, rel) = rest.split_once('/')?;
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let root = exports
        .get(index.parse::<usize>().ok()?)?
        .canonicalize()
        .ok()?;
    let mut path = root.clone();
    for seg in rel.split('/') {
        path.push(decode_segment(seg)?);
    }
    let real = path.canonicalize().ok()?;
    (real.starts_with(&root) && std::fs::metadata(&real).ok()?.is_file()).then_some(real)
}

/// Percent-encode a relative path for a `revival://` URL, segment by
/// segment: only unreserved ASCII stays literal, everything else is `%XX`.
pub fn encode_path(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .map(|seg| {
            seg.bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// [`resolve_served`], further limited to the movies the app has issued play
/// URLs for (canonical paths in `playable`): nothing else in an export, such
/// as the manifest, text or Lingo, is reachable through `revival://`.
pub fn serve_allowed(exports: &[PathBuf], playable: &[PathBuf], uri_path: &str) -> Option<PathBuf> {
    resolve_served(exports, uri_path).filter(|p| playable.contains(p))
}

/// Create a hidden scratch folder under `root` (`.<title>.reexport-<n>`) to
/// export into before it replaces the existing export.
pub fn allocate_scratch(root: &Path, title: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    let stem = safe_file_stem(title);
    for n in 1..10_000u32 {
        let candidate = root.join(format!(".{stem}.reexport-{n}"));
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free scratch folder name"))
}

/// Replace the export folder `old` with `new`, both directories strictly
/// inside `root`: `old` is renamed aside, `new` takes its name, and only then
/// is the old copy removed. If the second rename fails, `old` is put back.
pub fn swap_in(root: &Path, old: &Path, new: &Path) -> std::io::Result<()> {
    let root = root.canonicalize()?;
    let inside = |p: &Path| -> std::io::Result<PathBuf> {
        let real = p.canonicalize()?;
        if real != root && real.starts_with(&root) && real.is_dir() {
            Ok(real)
        } else {
            Err(std::io::Error::other(format!(
                "{} is not an export folder",
                p.display()
            )))
        }
    };
    let (old, new) = (inside(old)?, inside(new)?);
    let name = old
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut aside = None;
    for n in 1..10_000u32 {
        let candidate = root.join(format!(".{name}.old-{n}"));
        if std::fs::symlink_metadata(&candidate).is_err() {
            aside = Some(candidate);
            break;
        }
    }
    let aside =
        aside.ok_or_else(|| std::io::Error::other("no free name to move the old export aside"))?;
    std::fs::rename(&old, &aside)?;
    if let Err(e) = std::fs::rename(&new, &old) {
        let _ = std::fs::rename(&aside, &old);
        return Err(e);
    }
    std::fs::remove_dir_all(&aside)
}

/// Largest links.json read.
const MAX_LINKS_JSON: u64 = 4 * 1024 * 1024;

/// The files a playable layout (`<export>/play/`) may serve: `links.json`,
/// the movies it lists and the URLs of its links, each a regular file whose
/// canonical path is inside `play` (no symlinks out, no folders, nothing
/// unlisted). `links.json` is read back from disk, so it is not trusted.
pub fn play_allowlist(play: &Path) -> std::io::Result<Vec<PathBuf>> {
    let root = play.canonicalize()?;
    let file = root.join("links.json");
    if std::fs::symlink_metadata(&file)?.len() > MAX_LINKS_JSON {
        return Err(std::io::Error::other("links.json is too large"));
    }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file)?)
        .map_err(|e| std::io::Error::other(format!("links.json: {e}")))?;
    let mut rels: Vec<String> = vec!["links.json".into()];
    if let Some(s) = v.get("start").and_then(|s| s.as_str()) {
        rels.push(s.to_owned());
    }
    if let Some(list) = v.get("movies").and_then(|m| m.as_array()) {
        rels.extend(list.iter().filter_map(|m| m.as_str().map(str::to_owned)));
    }
    if let Some(map) = v.get("links").and_then(|l| l.as_object()) {
        rels.extend(
            map.values()
                .filter_map(|e| e.get("url").and_then(|u| u.as_str()).map(str::to_owned)),
        );
    }
    let mut out = Vec::new();
    for rel in rels {
        let parts: Vec<&str> = rel.split('/').collect();
        if parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains(['\\', '\0']))
        {
            continue;
        }
        let Ok(real) = root.join(&rel).canonicalize() else {
            continue;
        };
        if real.starts_with(&root)
            && std::fs::metadata(&real).is_ok_and(|m| m.is_file())
            && !out.contains(&real)
        {
            out.push(real);
        }
    }
    Ok(out)
}

/// The Content-Type for a file served from an export.
pub fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        Some("dir" | "dxr" | "dcr" | "cst" | "cxt" | "cct") => "application/x-director",
        Some("json") => "application/json",
        Some("mp4" | "m4v") => "video/mp4",
        Some("wav") => "audio/wav",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        _ => "application/octet-stream",
    }
}

/// The folder to delete for a library entry: `out_dir`, if it is a real
/// folder directly inside the export root. `None` if it is already gone.
/// Refused: the root itself, anything outside it or deeper in an export, a
/// symlink, and a folder that holds the entry's original work (`source`) or
/// is also used by another entry (`others`).
pub fn deletable_export(
    root: &Path,
    out_dir: &Path,
    source: &Path,
    others: &[PathBuf],
) -> std::io::Result<Option<PathBuf>> {
    let meta = match std::fs::symlink_metadata(out_dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let refuse = |why: &str| {
        Err(std::io::Error::other(format!(
            "{} was not deleted: {why}",
            out_dir.display()
        )))
    };
    let root = root.canonicalize()?;
    let real = out_dir.canonicalize()?;
    if !meta.is_dir() || real.parent() != Some(root.as_path()) {
        return refuse("it is not a folder directly inside the export folder");
    }
    if is_inside(&real, source) {
        return refuse("it holds the original work");
    }
    if others.iter().any(|o| is_inside(&real, o)) {
        return refuse("another library entry uses it");
    }
    Ok(Some(real))
}

/// Move `path` to the user's Trash; returns where it is now.
#[cfg(target_os = "macos")]
pub fn move_to_trash(path: &Path) -> std::io::Result<PathBuf> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let text = path
        .to_str()
        .ok_or_else(|| std::io::Error::other("the folder name is not valid text"))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    let mut now = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut now))
        .map_err(|e| std::io::Error::other(e.localizedDescription().to_string()))?;
    Ok(now
        .and_then(|u| u.path())
        .map(|p| PathBuf::from(p.to_string()))
        .unwrap_or_default())
}

#[cfg(not(target_os = "macos"))]
pub fn move_to_trash(_path: &Path) -> std::io::Result<PathBuf> {
    Err(std::io::Error::other(
        "the Trash is only supported on macOS",
    ))
}
