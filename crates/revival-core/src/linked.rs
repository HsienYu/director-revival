//! Linked files: a movie records the full path of each external file on the
//! author's machine (`Disk:Folder:file`, `C:\Folder\file` or `@:file`,
//! relative to the movie). Director itself looked next to the movie; here a
//! recorded path is matched by its tail against the movie's folder and its
//! ancestors up to the project root, and nowhere else.
//!
//! The paths come from untrusted files and are used to touch the file
//! system, so: no `.`/`..`/empty components, no recursive search, and a hit
//! must be a regular file whose canonical path lies inside the root.

use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// The outcome of resolving one recorded path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// The file, canonical, inside the root.
    Found(PathBuf),
    Missing,
    /// Several files match equally well (e.g. `x.aif` and `X.AIF;1`).
    Ambiguous(Vec<PathBuf>),
}

/// Most entries read from one folder while matching a name.
const MAX_ENTRIES: usize = 20_000;

/// Comparison key of a file name: NFC, lower case, without an ISO 9660
/// version suffix (`;1`) or a trailing dot.
pub(crate) fn key(name: &str) -> String {
    let mut s: String = name.nfc().collect::<String>().to_lowercase();
    if let Some(i) = s.rfind(';')
        && s[i + 1..].chars().all(|c| c.is_ascii_digit())
    {
        s.truncate(i);
    }
    while s.ends_with('.') && s.len() > 1 {
        s.pop();
    }
    s
}

/// The components of a recorded path and whether it is relative to the
/// movie (`@`). `None` if any component is empty-but-inner, `.`, `..`, or
/// has a NUL.
fn components(recorded: &str) -> Option<(Vec<String>, bool)> {
    let (rest, relative) = match recorded.strip_prefix('@') {
        Some(r) => (r, true),
        None => (recorded, false),
    };
    // a Windows drive (`C:\`) is the disk, like a Mac volume name
    let b = rest.as_bytes();
    let rest = if !relative
        && b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/')
    {
        &rest[3..]
    } else {
        rest
    };
    let mut parts: Vec<&str> = rest.split([':', '\\', '/']).collect();
    // leading separators (relative marker, absolute Unix path) and a
    // trailing one give empty ends; drop those, refuse empty inner parts
    while parts.first() == Some(&"") {
        parts.remove(0);
    }
    while parts.last() == Some(&"") {
        parts.pop();
    }
    if parts.is_empty()
        || parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\0'))
    {
        return None;
    }
    Some((parts.into_iter().map(str::to_owned).collect(), relative))
}

/// The entries of `dir` whose name key equals `want`'s.
fn matching(dir: &Path, want: &str) -> Vec<PathBuf> {
    let k = key(want);
    let Ok(list) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    list.flatten()
        .take(MAX_ENTRIES)
        .filter(|e| key(&e.file_name().to_string_lossy()) == k)
        .map(|e| e.path())
        .collect()
}

/// Follow `parts` from `anchor`, one folder level at a time. Returns every
/// regular file inside `root` it can reach.
fn walk(anchor: &Path, parts: &[String], root: &Path) -> Vec<PathBuf> {
    let mut here = vec![anchor.to_path_buf()];
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let mut next = Vec::new();
        for dir in &here {
            for p in matching(dir, part) {
                let Ok(real) = p.canonicalize() else { continue };
                if !real.starts_with(root) {
                    continue;
                }
                let Ok(meta) = std::fs::metadata(&real) else {
                    continue;
                };
                if (last && meta.is_file()) || (!last && meta.is_dir()) {
                    next.push(real);
                }
            }
        }
        if next.is_empty() {
            return next;
        }
        here = next;
    }
    here.sort();
    here.dedup();
    here
}

fn decide(hits: Vec<PathBuf>) -> Option<Resolved> {
    match hits.len() {
        0 => None,
        1 => hits.into_iter().next().map(Resolved::Found),
        _ => Some(Resolved::Ambiguous(hits)),
    }
}

/// Resolve `recorded` for a movie in `movie_dir` that belongs to the project
/// at `root`. Anchors are `movie_dir` and its ancestors up to `root` (just
/// `movie_dir` if it is not inside `root`); at each anchor the longest tail of
/// the path is tried first, down to a folder plus the file name. A bare file
/// name is matched only in `movie_dir`.
pub fn resolve(recorded: &str, movie_dir: &Path, root: &Path) -> Resolved {
    let Some((parts, relative)) = components(recorded) else {
        return Resolved::Missing;
    };
    let (Ok(movie_dir), Ok(root)) = (movie_dir.canonicalize(), root.canonicalize()) else {
        return Resolved::Missing;
    };
    let root = if movie_dir.starts_with(&root) {
        root
    } else {
        movie_dir.clone()
    };
    if relative && let Some(r) = decide(walk(&movie_dir, &parts, &root)) {
        return r;
    }
    let mut anchors = Vec::new();
    let mut a = movie_dir.as_path();
    loop {
        anchors.push(a.to_path_buf());
        if a == root {
            break;
        }
        match a.parent() {
            Some(p) if p.starts_with(&root) => a = p,
            _ => break,
        }
    }
    for anchor in &anchors {
        for k in (2..=parts.len()).rev() {
            if let Some(r) = decide(walk(anchor, &parts[parts.len() - k..], &root)) {
                return r;
            }
        }
    }
    decide(walk(&movie_dir, &parts[parts.len() - 1..], &root)).unwrap_or(Resolved::Missing)
}
