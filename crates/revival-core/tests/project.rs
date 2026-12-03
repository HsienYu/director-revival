#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! A folder or a mounted disc as one project: which Director files are in
//! it, which of them to export, and the export of all of them together.

mod common;

use revival_core::project::{self, Project};
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-proj-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn corpus(name: &str) -> Option<PathBuf> {
    common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with(name))
}

fn fixture(name: &str) -> Option<PathBuf> {
    common::require_fixture(name)
}

fn names(list: &[PathBuf], root: &Path) -> Vec<String> {
    list.iter()
        .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn loose_movies_are_chosen_over_projectors() {
    let (Some(a), Some(b), Some(exe)) = (
        corpus("D5-win/clickon.dir"),
        corpus("D5-win/switch_movie_test.dir"),
        fixture("projector_d100.exe"),
    ) else {
        return;
    };
    let root = tmp("loose");
    std::fs::copy(&a, root.join("Menu.dir")).unwrap();
    std::fs::create_dir_all(root.join("PC")).unwrap();
    std::fs::copy(&b, root.join("PC/Titre.dir")).unwrap();
    std::fs::copy(&exe, root.join("Play.exe")).unwrap();
    std::fs::create_dir_all(root.join("DATA")).unwrap();
    std::fs::write(root.join("DATA/sound.aif"), b"FORM....AIFF").unwrap();
    let p = project::scan(&root).unwrap();
    assert_eq!(names(&p.movies, &root), vec!["Menu.dir", "PC/Titre.dir"]);
    assert_eq!(names(&p.projectors, &root), vec!["Play.exe"]);
    assert_eq!(names(&p.chosen(), &root), vec!["Menu.dir", "PC/Titre.dir"]);
}

#[test]
fn without_loose_movies_one_projector_is_chosen_mac_first() {
    let (Some(exe), Some(osx)) = (
        fixture("projector_d100.exe"),
        fixture("projector_d100_mac_osx.data"),
    ) else {
        return;
    };
    let root = tmp("proj");
    std::fs::copy(&exe, root.join("Work.exe")).unwrap();
    std::fs::copy(&osx, root.join("Work.osx")).unwrap();
    let p = project::scan(&root).unwrap();
    assert_eq!(p.projectors.len(), 2);
    assert_eq!(
        names(&p.chosen(), &root),
        vec!["Work.osx"],
        "one copy of the work, the Mac one"
    );
}

#[test]
fn the_scan_stays_inside_and_skips_what_it_should() {
    let Some(a) = corpus("D5-win/clickon.dir") else {
        return;
    };
    let outside = tmp("outside");
    std::fs::copy(&a, outside.join("Secret.dir")).unwrap();
    let root = tmp("inside");
    std::fs::copy(&a, root.join("Main.dir")).unwrap();
    // a symlinked folder and file pointing out are not followed
    std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
    std::os::unix::fs::symlink(outside.join("Secret.dir"), root.join("Secret.dir")).unwrap();
    // hidden folders (.Trashes, .Spotlight) are skipped
    std::fs::create_dir_all(root.join(".hidden")).unwrap();
    std::fs::copy(&a, root.join(".hidden/Hidden.dir")).unwrap();
    // too deep
    let mut deep = root.clone();
    for i in 0..12 {
        deep = deep.join(format!("d{i}"));
    }
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::copy(&a, deep.join("Deep.dir")).unwrap();
    // a file named like a movie that is not one
    std::fs::write(root.join("Fake.dir"), b"not a movie").unwrap();
    let p = project::scan(&root).unwrap();
    assert_eq!(names(&p.movies, &root), vec!["Main.dir"]);
}

#[test]
fn an_empty_folder_has_nothing_to_export() {
    let root = tmp("empty");
    let p: Project = project::scan(&root).unwrap();
    assert!(p.chosen().is_empty());
}

#[test]
fn the_le_papillon_folder_is_one_project_of_three_movies() {
    let Some(root) = common::require_sample("Multilingue") else {
        return;
    };
    let root = root.canonicalize().unwrap();
    let p = project::scan(&root).unwrap();
    assert_eq!(
        names(&p.movies, &root),
        vec!["Menu.dir", "Papillon.dir", "Titre.dir"]
    );
    assert_eq!(
        names(&p.projectors, &root),
        vec!["Le_Papillon.exe", "Le_Papillon.osx"]
    );
    assert_eq!(p.chosen().len(), 3);
}

#[test]
fn a_project_exports_its_movies_with_their_linked_files() {
    use revival_core::pipeline::{self, Linking, ProjectRequest};
    let Some(root) = common::require_sample("Multilingue") else {
        return;
    };
    let out = tmp("export");
    let req = ProjectRequest {
        root: &root,
        title: None,
        out_dir: &out,
        options: Default::default(),
        decompiler: None,
        linking: Some(Linking {
            root: None,
            video: None,
        }),
    };
    let summary = pipeline::export_project(&req).unwrap();
    let labels: Vec<&str> = summary.movies.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(labels, vec!["Menu", "Papillon", "Titre"]);
    for m in &summary.movies {
        assert_eq!(m.rel_dir, m.label, "each movie in its own folder");
        assert!(m.outcome.is_ok(), "{}: {:?}", m.label, m.outcome);
    }
    // Titre's sound was authored under 'PC:DATA:SONS', found from the root
    assert!(out.join("Titre/linked/DATA/SONS/00_Prologue.wav").is_file());
    assert!(
        out.join("index.html").is_file(),
        "one viewer for the project"
    );
    // the playable copies keep their names, for go(1, "Papillon")
    assert!(out.join("Papillon/movie/Papillon.dir").is_file());
}

#[test]
fn any_source_is_opened_the_right_way() {
    use revival_core::pipeline::{Source, open_source};
    let Some(movie) = corpus("D5-win/clickon.dir") else {
        return;
    };
    // a folder
    let folder = tmp("src-folder");
    std::fs::copy(&movie, folder.join("Main.dir")).unwrap();
    assert!(matches!(open_source(&folder).unwrap(), Source::Folder(_)));
    // a single movie
    assert!(matches!(
        open_source(&folder.join("Main.dir")).unwrap(),
        Source::File(_)
    ));
    // a Toast burn project is explained, not opened
    let toast = folder.join("burn project");
    let mut t = b"TISO\0\0\0\x01".to_vec();
    t.resize(4096, 0);
    std::fs::write(&toast, t).unwrap();
    let e = open_source(&toast).unwrap_err().to_string();
    assert!(e.contains("Toast"), "{e}");
    // a disc image: mounted, exported as a project, detached afterwards
    let img = tmp("src-img").join("Work.iso");
    let ok = std::process::Command::new("/usr/bin/hdiutil")
        .args([
            "makehybrid",
            "-quiet",
            "-iso",
            "-joliet",
            "-hfs",
            "-default-volume-name",
            "WORK",
            "-o",
        ])
        .arg(&img)
        .arg(&folder)
        .status()
        .unwrap()
        .success();
    if !ok {
        eprintln!("SKIP: hdiutil makehybrid failed");
        return;
    }
    let out = tmp("src-out");
    let points;
    {
        let src = open_source(&img).unwrap();
        let Source::Disc { mounted, .. } = &src else {
            panic!("expected a disc")
        };
        points = mounted.points().to_vec();
        let summary = src.export(&out, &Default::default(), None, None).unwrap();
        assert_eq!(
            summary.title, "Work",
            "named after the image, not the mount point"
        );
        assert_eq!(summary.movies.len(), 1);
        assert!(
            summary.movies[0].outcome.is_ok(),
            "{:?}",
            summary.movies[0].outcome
        );
    }
    let info = std::process::Command::new("/usr/bin/hdiutil")
        .arg("info")
        .output()
        .unwrap();
    let info = String::from_utf8_lossy(&info.stdout);
    assert!(
        points.iter().all(|p| !info.contains(&*p.to_string_lossy())),
        "detached"
    );
}
