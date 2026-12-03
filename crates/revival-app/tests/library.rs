#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The saved library: what was added before, kept across launches. The file
//! is read back from disk, so every path in it is checked again on load.

use revival_app::library::{Entry, Library, StoredMovie, fingerprint};
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-lib-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// An export folder under `root` with one saved movie, like the pipeline writes.
fn export(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("movie")).unwrap();
    std::fs::write(dir.join("movie").join(format!("{name}_1.dxr")), b"XFIR").unwrap();
    std::fs::write(dir.join("index.html"), b"<!doctype html>").unwrap();
    dir
}

fn entry(out_dir: &Path, fp: &str) -> Entry {
    let name = out_dir
        .file_name()
        .map_or("root".into(), |n| n.to_string_lossy().into_owned());
    Entry {
        id: fp[..12].to_owned(),
        fingerprint: fp.to_owned(),
        encoding: None,
        source: PathBuf::from("/nowhere/Vigilance 1.0.app"),
        title: name.clone(),
        out_dir: out_dir.to_path_buf(),
        added: 1,
        incomplete: 0,
        lingo_available: true,
        viewer: true,
        movies: vec![StoredMovie {
            label: format!("{name}_1"),
            rel_dir: String::new(),
            exported: 3,
            unsupported: 0,
            skipped: 0,
            failed: 0,
            lingo: "2".into(),
            error: None,
        }],
    }
}

const FP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const FP2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn fingerprint_depends_on_the_bytes_and_the_encoding() {
    let a = fingerprint(b"XFIR movie", None);
    assert_eq!(a.len(), 64);
    assert_eq!(a, fingerprint(b"XFIR movie", None));
    assert_ne!(a, fingerprint(b"XFIR movie!", None));
    assert_ne!(a, fingerprint(b"XFIR movie", Some("big5")));
    assert_eq!(
        fingerprint(b"x", Some("auto")),
        fingerprint(b"x", None),
        "auto is the default"
    );
}

#[test]
fn a_saved_library_loads_back() {
    let root = tmp("root");
    let state = tmp("state");
    let file = state.join("library.json");
    let mut lib = Library::default();
    lib.upsert(entry(&export(&root, "Vigilance"), FP));
    lib.save(&file).unwrap();
    let (back, note) = Library::load(&file, &root);
    assert!(note.is_none());
    assert_eq!(back.entries.len(), 1);
    assert_eq!(back.find(FP).unwrap().title, "Vigilance");
    assert!(back.find(FP2).is_none());
}

#[test]
fn no_file_yet_is_an_empty_library() {
    let (lib, note) = Library::load(&tmp("none").join("library.json"), &tmp("root"));
    assert!(lib.entries.is_empty() && note.is_none());
}

#[test]
fn upsert_replaces_the_entry_with_the_same_fingerprint() {
    let root = tmp("root");
    let mut lib = Library::default();
    lib.upsert(entry(&export(&root, "A"), FP));
    let mut again = entry(&export(&root, "A"), FP);
    again.added = 2;
    lib.upsert(again);
    assert_eq!(lib.entries.len(), 1);
    assert_eq!(lib.entries[0].added, 2);
    lib.upsert(entry(&export(&root, "B"), FP2));
    assert_eq!(lib.entries.len(), 2);
    assert!(lib.remove(FP[..12].as_ref()));
    assert_eq!(lib.entries.len(), 1);
    assert!(!lib.remove("missing"));
}

#[test]
fn a_corrupt_file_is_kept_aside_and_the_library_starts_empty() {
    let state = tmp("state");
    let file = state.join("library.json");
    std::fs::write(&file, b"{ not json").unwrap();
    let (lib, note) = Library::load(&file, &tmp("root"));
    assert!(lib.entries.is_empty());
    assert!(note.is_some());
    assert!(!file.exists(), "the corrupt file is moved aside");
    let kept: Vec<_> = std::fs::read_dir(&state).unwrap().flatten().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read(kept[0].path()).unwrap(), b"{ not json");
}

#[test]
fn entries_pointing_outside_the_export_root_are_dropped() {
    // hostile or stale library file: only exports inside the root survive
    let root = tmp("root");
    let outside = tmp("outside");
    let state = tmp("state");
    let file = state.join("library.json");
    let good = export(&root, "Good");
    let elsewhere = export(&outside, "Elsewhere");
    std::os::unix::fs::symlink(&elsewhere, root.join("Link")).unwrap();
    let missing = root.join("Gone");
    let dotdot = root
        .join("..")
        .join(outside.file_name().unwrap())
        .join("Elsewhere");
    let mut lib = Library::default();
    for (i, dir) in [
        &good,
        &elsewhere,
        &root.join("Link"),
        &missing,
        &dotdot,
        &root,
        &PathBuf::from("/"),
    ]
    .into_iter()
    .enumerate()
    {
        let fp = format!("{i:0>64}");
        lib.upsert(entry(dir, &fp));
    }
    lib.save(&file).unwrap();
    let (back, _) = Library::load(&file, &root);
    let kept: Vec<_> = back.entries.iter().map(|e| e.out_dir.clone()).collect();
    assert_eq!(
        kept,
        vec![good.canonicalize().unwrap()],
        "only the export inside the root"
    );
}

#[test]
fn playable_movies_come_from_the_export_folder_not_the_file() {
    let root = tmp("root");
    let dir = export(&root, "Vigilance");
    let mut e = entry(&dir, FP);
    // a forged label must not lead anywhere outside the export's movie folder
    e.movies.push(StoredMovie {
        label: "../../../../etc/passwd".into(),
        ..e.movies[0].clone()
    });
    e.movies.push(StoredMovie {
        rel_dir: "../..".into(),
        ..e.movies[0].clone()
    });
    let found = e.movie_files();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "Vigilance_1");
    assert_eq!(
        found[0].1,
        dir.join("movie")
            .join("Vigilance_1.dxr")
            .canonicalize()
            .unwrap()
    );
    // a symlink in the movie folder that points out is not a movie
    std::fs::remove_file(dir.join("movie/Vigilance_1.dxr")).unwrap();
    let outside = tmp("out");
    std::fs::write(outside.join("secret.dxr"), b"x").unwrap();
    std::os::unix::fs::symlink(
        outside.join("secret.dxr"),
        dir.join("movie/Vigilance_1.dxr"),
    )
    .unwrap();
    assert!(e.movie_files().is_empty());
}

#[test]
fn a_moved_source_is_reported_not_dropped() {
    let root = tmp("root");
    let e = entry(&export(&root, "Vigilance"), FP);
    assert!(!e.source_exists());
}
