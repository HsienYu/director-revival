#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Resolving the paths a movie recorded for its linked files (on the
//! author's machine) to files next to the movie today.

use revival_core::linked::{Resolved, resolve};
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "revival-linked-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn touch(root: &Path, rel: &str) -> PathBuf {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, b"data").unwrap();
    p.canonicalize().unwrap()
}

fn found(r: Resolved) -> PathBuf {
    match r {
        Resolved::Found(p) => p,
        other => panic!("expected Found, got {other:?}"),
    }
}

#[test]
fn an_old_mac_path_finds_the_file_by_its_tail() {
    // Titre.dir, authored on another machine
    let root = tmp("mac");
    let want = touch(&root, "DATA/SONS/00_Prologue.aif");
    let r = resolve(
        "Macintosh HD:\u{2022} Travaux:\u{2022} Petit Papillon:PC:DATA:SONS:00_Prologue.aif",
        &root,
        &root,
    );
    assert_eq!(found(r), want);
}

#[test]
fn windows_and_relative_paths_resolve_too() {
    let root = tmp("win");
    let want = touch(&root, "DATA/VIDEOS/clip.mov");
    assert_eq!(
        found(resolve(
            "C:\\Papillon\\DATA\\VIDEOS\\clip.mov",
            &root,
            &root
        )),
        want
    );
    assert_eq!(found(resolve("@:DATA:VIDEOS:clip.mov", &root, &root)), want);
    assert_eq!(
        found(resolve("@\\DATA\\VIDEOS\\clip.mov", &root, &root)),
        want
    );
    assert_eq!(found(resolve("@/DATA/VIDEOS/clip.mov", &root, &root)), want);
}

#[test]
fn case_normalization_and_iso_names_are_ignored() {
    let root = tmp("names");
    // an ISO 9660 name in upper case with a version suffix
    let iso = touch(&root, "DATA/SONS/00_PROLOGUE.AIF;1");
    assert_eq!(
        found(resolve("Disk:data:sons:00_prologue.aif", &root, &root)),
        iso
    );
    // decomposed accents on disk (HFS+, Dropbox), composed in the movie
    let nfd = touch(&root, "DATA/e\u{301}te\u{301}.aif");
    assert_eq!(
        found(resolve("Disk:DATA:\u{e9}t\u{e9}.aif", &root, &root)),
        nfd
    );
}

#[test]
fn ancestors_up_to_the_root_are_searched_but_not_beyond() {
    let outer = tmp("outer");
    let root = outer.join("project");
    let movie_dir = root.join("PC");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let want = touch(&root, "DATA/SONS/x.aif");
    assert_eq!(
        found(resolve("Disk:Papillon:DATA:SONS:x.aif", &movie_dir, &root)),
        want
    );
    // a file above the root is not reachable, even if its tail matches
    touch(&outer, "OTHER/y.aif");
    assert_eq!(
        resolve("Disk:OTHER:y.aif", &movie_dir, &root),
        Resolved::Missing
    );
}

#[test]
fn a_bare_name_matches_only_in_the_movies_own_folder() {
    let root = tmp("bare");
    touch(&root, "DATA/SONS/x.aif");
    // only the file name agrees: not enough to pick a file in a subfolder
    assert_eq!(
        resolve("Disk:Elsewhere:x.aif", &root, &root),
        Resolved::Missing
    );
    let here = touch(&root, "y.aif");
    assert_eq!(found(resolve("Disk:Elsewhere:y.aif", &root, &root)), here);
}

#[test]
fn hostile_paths_never_leave_the_root() {
    let outer = tmp("hostile");
    let root = outer.join("project");
    std::fs::create_dir_all(&root).unwrap();
    touch(&outer, "secret.txt");
    touch(&outer, "etc/passwd");
    for path in [
        "..:secret.txt",
        "Disk:..:..:secret.txt",
        "@:..:secret.txt",
        "C:\\..\\secret.txt",
        "../secret.txt",
        "/etc/passwd",
        "Disk:etc:passwd\0",
        "",
        ":",
        "Disk:.:secret.txt",
    ] {
        assert_eq!(resolve(path, &root, &root), Resolved::Missing, "{path:?}");
    }
    // a symlink inside the root that points out is not a match
    std::os::unix::fs::symlink(outer.join("secret.txt"), root.join("link.aif")).unwrap();
    assert_eq!(resolve("Disk:link.aif", &root, &root), Resolved::Missing);
    // a folder is not a file
    std::fs::create_dir_all(root.join("DATA/SONS")).unwrap();
    assert_eq!(resolve("Disk:DATA:SONS", &root, &root), Resolved::Missing);
}

#[test]
fn two_files_with_the_same_name_key_are_ambiguous() {
    let root = tmp("ambiguous");
    touch(&root, "DATA/x.aif");
    touch(&root, "DATA/X.AIF;1");
    match resolve("Disk:DATA:x.aif", &root, &root) {
        Resolved::Ambiguous(list) => assert_eq!(list.len(), 2),
        other => panic!("expected Ambiguous, got {other:?}"),
    }
}

#[test]
fn a_movie_outside_the_root_only_searches_its_own_folder() {
    let a = tmp("a");
    let b = tmp("b");
    touch(&b, "DATA/x.aif");
    assert_eq!(resolve("Disk:DATA:x.aif", &a, &b), Resolved::Missing);
}

mod common;

#[test]
fn every_linked_member_of_le_papillon_resolves() {
    use revival_core::{cast, riff::Movie};
    for name in ["Multilingue/Titre.dir", "Multilingue/Papillon.dir"] {
        let Some(p) = common::require_sample(name) else {
            continue;
        };
        let dir = p.parent().unwrap();
        let data = std::fs::read(&p).unwrap();
        let movie = Movie::parse(&data).unwrap();
        let mut n = 0;
        for m in cast::members(&movie).unwrap() {
            let Some(path) = &m.linked_file else { continue };
            n += 1;
            match resolve(path, dir, dir) {
                Resolved::Found(f) => assert!(f.starts_with(dir.canonicalize().unwrap())),
                other => panic!("{name} member {:?}: {path} -> {other:?}", m.name),
            }
        }
        assert!(n > 0, "{name} has linked members");
        eprintln!("{name}: {n} linked members resolved");
    }
}
