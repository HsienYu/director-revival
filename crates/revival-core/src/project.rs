//! A folder or a mounted disc as one project. Director works were shipped
//! as several movies plus folders of media, often with a projector for each
//! platform; this finds the Director files under a root and picks what to
//! export: the loose movies and casts when there are any (the projectors
//! hold copies of them), otherwise one projector, the Mac one first.
//!
//! The root was chosen by the user, so it is walked, but within bounds: no
//! symlinks, no hidden folders, a depth and entry limit, and only a few
//! header bytes are read from each file to classify it.

use crate::container::{self, ContainerKind};
use crate::error::Result;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 50_000;

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub root: PathBuf,
    /// Standalone movies (.dir, .dxr, .dcr), sorted.
    pub movies: Vec<PathBuf>,
    /// Standalone casts (.cst, .cxt, .cct), sorted.
    pub casts: Vec<PathBuf>,
    /// Projectors (Windows .exe, Mac executables, .app bundles), sorted.
    pub projectors: Vec<PathBuf>,
}

impl Project {
    /// What to export: the loose movies and casts if there are movies,
    /// otherwise the best projector (Mac OS X, then classic Mac, then
    /// Windows), otherwise the loose casts.
    pub fn chosen(&self) -> Vec<PathBuf> {
        if !self.movies.is_empty() {
            return self.movies.iter().chain(&self.casts).cloned().collect();
        }
        if let Some(best) = self.best_projector() {
            return vec![best];
        }
        self.casts.clone()
    }

    /// The projector to use: Mac OS X, then classic Mac, then Windows.
    pub fn best_projector(&self) -> Option<PathBuf> {
        let rank = |p: &PathBuf| match container::open(p).map(|c| c.kind) {
            Ok(ContainerKind::MacAppBundle) => 0,
            Ok(ContainerKind::MacMachO) => 1,
            Ok(ContainerKind::MacClassic) => 2,
            Ok(ContainerKind::MacBinary) => 3,
            _ => 4,
        };
        self.projectors
            .iter()
            .min_by_key(|p| (rank(p), (*p).clone()))
            .cloned()
    }
}

/// What a file's first bytes say it is.
enum Head {
    Movie,
    Cast,
    MaybeProjector,
    Other,
}

fn head_of(path: &Path) -> Head {
    let mut b = [0u8; 12];
    let Ok(mut f) = std::fs::File::open(path) else {
        return Head::Other;
    };
    if f.read_exact(&mut b).is_err() {
        return Head::Other;
    }
    if &b[0..4] == b"RIFX" || &b[0..4] == b"XFIR" {
        let codec = if &b[0..4] == b"XFIR" {
            [b[11], b[10], b[9], b[8]]
        } else {
            [b[8], b[9], b[10], b[11]]
        };
        return match &codec {
            b"MV93" | b"FGDM" => Head::Movie,
            b"MC95" | b"FGDC" => Head::Cast,
            _ => Head::Other,
        };
    }
    let projector = &b[0..2] == b"MZ"
        || &b[0..4] == b"Joy!"
        || &b[0..2] == b"PJ"
        || &b[2..4] == b"JP"
        || [
            [0xCF, 0xFA, 0xED, 0xFE],
            [0xCE, 0xFA, 0xED, 0xFE],
            [0xCA, 0xFE, 0xBA, 0xBE],
            [0xFE, 0xED, 0xFA, 0xCE],
        ]
        .iter()
        .any(|m| b[0..4] == *m);
    if projector {
        Head::MaybeProjector
    } else {
        Head::Other
    }
}

fn is_projector(path: &Path) -> bool {
    container::open(path)
        .is_ok_and(|c| c.kind != ContainerKind::Standalone && !container::movies(&c).is_empty())
}

fn walk(dir: &Path, depth: usize, seen: &mut usize, p: &mut Project) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = list.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        let path = e.path();
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if name.to_ascii_lowercase().ends_with(".app") {
                if is_projector(&path) {
                    p.projectors.push(path);
                }
            } else if depth < MAX_DEPTH {
                walk(&path, depth + 1, seen, p);
            }
        } else if meta.is_file() {
            match head_of(&path) {
                Head::Movie => p.movies.push(path),
                Head::Cast => p.casts.push(path),
                Head::MaybeProjector if is_projector(&path) => p.projectors.push(path),
                _ => {}
            }
        }
    }
}

/// Find the Director files under `root`.
pub fn scan(root: &Path) -> Result<Project> {
    let root = root.canonicalize()?;
    let mut p = Project {
        root: root.clone(),
        ..Project::default()
    };
    let mut seen = 0;
    walk(&root, 0, &mut seen, &mut p);
    p.movies.sort();
    p.casts.sort();
    p.projectors.sort();
    Ok(p)
}
