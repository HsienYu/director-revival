//! Locate local sample works for integration tests.
//!
//! Samples are copyrighted artwork kept in the gitignored `samples/` directory of
//! the main checkout, so they are absent from worktrees and fresh clones. A test
//! that needs one calls [`require_sample`]: it returns `None` (and prints a visible
//! SKIP line) when the sample is missing, unless `REVIVAL_REQUIRE_SAMPLES=1`, in
//! which case a missing sample fails the test.

#![allow(dead_code)]

pub mod bmp;

use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// Return `dir/name` from the first directory that contains it.
/// `name` must be a plain relative path: absolute paths and `..` are refused,
/// so a test can never be pointed outside the sample directories.
pub fn find_sample(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let rel = Path::new(name);
    if name.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    dirs.iter().map(|d| d.join(rel)).find(|p| p.exists())
}

/// Default search order: `$REVIVAL_SAMPLES_DIR`, then `samples/` in the main
/// checkout (found through git's common dir, so worktrees work too).
pub fn sample_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = std::env::var_os("REVIVAL_SAMPLES_DIR") {
        dirs.push(PathBuf::from(d));
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Ok(out) = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(manifest)
        .output()
        && out.status.success()
    {
        let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        if let Some(main_checkout) = common.parent() {
            dirs.push(main_checkout.join("samples"));
        }
    }
    dirs
}

pub fn require_sample(name: &str) -> Option<PathBuf> {
    let found = find_sample(name, &sample_dirs());
    if found.is_none() {
        if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
            panic!("sample {name:?} not found and REVIVAL_REQUIRE_SAMPLES=1");
        }
        eprintln!("SKIP: sample {name:?} not found (set REVIVAL_SAMPLES_DIR)");
    }
    found
}

/// Directories holding the unpacker.py fixtures: this worktree's `fixtures/`
/// first, then the main checkout's.
pub fn fixture_dirs() -> Vec<PathBuf> {
    let rel = Path::new("fixtures/unpacker/test_files");
    let mut dirs = vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    ];
    for d in sample_dirs() {
        if let Some(root) = d.parent() {
            dirs.push(root.join(rel));
        }
    }
    dirs
}

pub fn require_fixture(name: &str) -> Option<PathBuf> {
    let found = find_sample(name, &fixture_dirs());
    if found.is_none() {
        if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
            panic!("fixture {name:?} not found (run scripts/fetch_fixtures.sh)");
        }
        eprintln!("SKIP: fixture {name:?} not found (run scripts/fetch_fixtures.sh)");
    }
    found
}

/// Every Director file under the fetched openly licensed corpora
/// (`scripts/fetch_corpora.sh`), sorted; empty (with a SKIP line) if absent.
pub fn corpus_files() -> Vec<PathBuf> {
    let root = fixture_dirs()
        .into_iter()
        .filter_map(|d| d.parent().and_then(Path::parent).map(|f| f.join("corpora")))
        .find(|d| d.is_dir());
    let Some(root) = root else {
        if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
            panic!("corpora not found (run scripts/fetch_corpora.sh)");
        }
        eprintln!("SKIP: corpora not found (run scripts/fetch_corpora.sh)");
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
                ["dir", "dxr", "dcr", "cst", "cxt", "cct"]
                    .contains(&x.to_ascii_lowercase().as_str())
            }) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// The vendored ProjectorRays binary (scripts/build_projectorrays.sh), from
/// this worktree or the main checkout; `None` with a SKIP line if absent.
pub fn projectorrays() -> Option<PathBuf> {
    let rel = Path::new("vendor/projectorrays/bin/projectorrays");
    let mut roots = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")];
    roots.extend(
        sample_dirs()
            .iter()
            .filter_map(|d| d.parent().map(Path::to_path_buf)),
    );
    let found = roots.into_iter().map(|r| r.join(rel)).find(|p| p.is_file());
    if found.is_none() {
        if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
            panic!("ProjectorRays not built (run scripts/build_projectorrays.sh)");
        }
        eprintln!("SKIP: ProjectorRays not built (run scripts/build_projectorrays.sh)");
    }
    found
}
