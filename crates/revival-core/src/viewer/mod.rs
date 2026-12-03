//! A static, offline website for browsing an export: `index.html`,
//! `viewer.css` and `viewer.js` are fixed files compiled into the binary;
//! everything taken from the movie lives in `data.js`, written here as JSON
//! whose every non-ASCII and HTML-significant character is a `\uXXXX`
//! escape, so no name, text or Lingo can end the script or inject markup.
//! The page inserts data only with `textContent`/`setAttribute` and
//! percent-encodes each path segment it turns into a URL. It is loaded with
//! `<script src>`, not `fetch`, so it works when opened from `file://`.

use crate::error::{Error, Result};
use crate::export::Report;
use std::fmt::Write as _;
use std::path::Path;

const INDEX_HTML: &str = include_str!("assets/index.html");
const VIEWER_JS: &str = include_str!("assets/viewer.js");
const VIEWER_CSS: &str = include_str!("assets/viewer.css");

/// Inline at most this much of one text member or Lingo file.
const MAX_INLINE_BYTES: u64 = 1024 * 1024;
/// Stop inlining text once data.js would exceed this.
const MAX_DATA_BYTES: usize = 64 * 1024 * 1024;

/// One exported movie: its label, its folder relative to the site root
/// (empty for the root itself) and the export report.
#[derive(Debug, Clone)]
pub struct MovieExport {
    pub label: String,
    pub dir: String,
    pub report: Report,
}

/// A JSON string literal that is pure ASCII and contains no `<`, `>` or `&`.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' if !matches!(c, '<' | '>' | '&') => out.push(c),
            _ => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
    out
}

fn opt_str(v: Option<&str>) -> String {
    v.map_or_else(|| "null".to_owned(), json_string)
}

fn opt_num<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "null".to_owned(), |n| n.to_string())
}

/// Read a file we wrote ourselves, refusing symlinks and capping the size.
fn read_capped(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_INLINE_BYTES)
        .read_to_end(&mut buf)
        .ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn lingo_files(root: &Path, rel: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        let name = e.file_name().to_string_lossy().into_owned();
        let child = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        if meta.is_dir() {
            lingo_files(root, &child, out);
        } else if meta.is_file() && child.ends_with(".ls") {
            out.push((child, e.path()));
        }
    }
}

fn movie_json(root: &Path, m: &MovieExport, budget: &mut usize) -> String {
    let dir = if m.dir.is_empty() {
        root.to_path_buf()
    } else {
        root.join(&m.dir)
    };
    let mut libraries: Vec<&str> = Vec::new();
    for r in &m.report.rows {
        if !libraries.contains(&r.library.as_str()) {
            libraries.push(&r.library);
        }
    }
    let mut j = String::new();
    let _ = write!(
        j,
        "{{\"label\":{},\"dir\":{},\"libraries\":[",
        json_string(&m.label),
        json_string(&m.dir)
    );
    j.push_str(
        &libraries
            .iter()
            .map(|l| json_string(l))
            .collect::<Vec<_>>()
            .join(","),
    );
    j.push_str("],\"members\":[");
    for (i, r) in m.report.rows.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let text = r
            .file
            .as_deref()
            .filter(|f| f.ends_with(".txt") && *budget > 0)
            .and_then(|f| read_capped(&dir.join(f)));
        let _ = write!(
            j,
            "{{\"lib\":{},\"num\":{},\"kind\":{},\"name\":{},\"file\":{},\"original\":{},\"w\":{},\"h\":{},\"bpp\":{},\"regX\":{},\"regY\":{},\"status\":{},\"note\":{}",
            json_string(&r.library),
            r.member,
            json_string(&r.kind),
            json_string(&r.name),
            opt_str(r.file.as_deref()),
            opt_str(r.original.as_deref()),
            opt_num(r.width),
            opt_num(r.height),
            opt_num(r.bpp),
            opt_num(r.reg.map(|v| v.0)),
            opt_num(r.reg.map(|v| v.1)),
            json_string(r.status),
            json_string(&r.note),
        );
        if let Some(t) = text {
            let s = json_string(&t);
            *budget = budget.saturating_sub(s.len());
            let _ = write!(j, ",\"text\":{s}");
        }
        j.push('}');
    }
    j.push_str("],\"lingo\":[");
    let mut files = Vec::new();
    lingo_files(&dir, "lingo", &mut files);
    let mut first = true;
    for (rel, path) in files {
        let Some(src) = read_capped(&path).filter(|_| *budget > 0) else {
            continue;
        };
        let s = json_string(&src);
        *budget = budget.saturating_sub(s.len());
        if !first {
            j.push(',');
        }
        first = false;
        let _ = write!(j, "{{\"path\":{},\"source\":{s}}}", json_string(&rel));
    }
    j.push(']');
    // the controls summary (controls.json), as a string the page parses:
    // the file is read back from disk, so it never becomes code here
    if let Some(c) = read_capped(&dir.join("controls.json")) {
        let s = json_string(&c);
        *budget = budget.saturating_sub(s.len());
        let _ = write!(j, ",\"controls\":{s}");
    }
    if let Some(c) = read_capped(&dir.join("compat.json")) {
        let s = json_string(&c);
        *budget = budget.saturating_sub(s.len());
        let _ = write!(j, ",\"compat\":{s}");
    }
    j.push('}');
    j
}

/// Write the viewer for the given exports into `root`. Refuses to touch an
/// existing page: every target file must be absent.
pub fn build(root: &Path, title: &str, movies: &[MovieExport]) -> Result<()> {
    let names = ["index.html", "viewer.css", "viewer.js", "data.js"];
    if let Some(existing) = names.iter().find(|n| root.join(n).exists()) {
        return Err(Error::Unsupported(format!(
            "{} already exists in {}; not overwritten",
            existing,
            root.display()
        )));
    }
    let mut budget = MAX_DATA_BYTES;
    let mut data = String::from("window.REVIVAL_DATA = {");
    let _ = write!(
        data,
        "\"title\":{},\"generator\":{},\"movies\":[",
        json_string(title),
        json_string(concat!("revival ", env!("CARGO_PKG_VERSION")))
    );
    data.push_str(
        &movies
            .iter()
            .map(|m| movie_json(root, m, &mut budget))
            .collect::<Vec<_>>()
            .join(","),
    );
    data.push_str("]};\n");
    for (name, body) in [
        ("index.html", INDEX_HTML),
        ("viewer.css", VIEWER_CSS),
        ("viewer.js", VIEWER_JS),
        ("data.js", data.as_str()),
    ] {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?;
        std::io::Write::write_all(&mut f, body.as_bytes())?;
    }
    Ok(())
}
