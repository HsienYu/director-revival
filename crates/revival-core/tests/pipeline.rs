#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The whole export of one input (shared by the CLI and the desktop app).

mod common;

use revival_core::Error;
use revival_core::export::Options;
use revival_core::pipeline::{self, Lingo, Request};
use std::path::PathBuf;

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("revival-pipeline-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn request<'a>(input: &'a std::path::Path, out: &'a std::path::Path) -> Request<'a> {
    Request {
        input,
        out_dir: out,
        options: Options::default(),
        decompiler: None,
        viewer: true,
        linking: None,
    }
}

#[test]
fn a_single_movie_exports_into_the_output_folder_itself() {
    let Some(input) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let out = tempdir("single");
    let s = pipeline::export_input(&request(&input, &out)).unwrap();
    assert_eq!(s.title, "Vigilance 1.0");
    assert_eq!(s.movies.len(), 1);
    let m = &s.movies[0];
    assert_eq!(
        (m.label.as_str(), m.rel_dir.as_str()),
        ("Vigilance 1.0_1", "")
    );
    assert_eq!(m.outcome.as_ref().unwrap().exported, 3626);
    assert_eq!(m.lingo, Lingo::Off);
    assert!(m.complete());
    assert_eq!(s.viewer.as_ref().unwrap(), &out.join("index.html"));
    assert_eq!(s.failed(), 0);
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn several_movies_get_one_folder_each_and_one_viewer() {
    let Some(input) = common::require_fixture("projector_d40_16bit.exe") else {
        return;
    };
    let out = tempdir("multi");
    let s = pipeline::export_input(&request(&input, &out)).unwrap();
    assert_eq!(s.movies.len(), 17);
    assert_eq!(s.movies[4].rel_dir, "projector_d40_16bit_5");
    assert!(out.join("projector_d40_16bit_5/manifest.csv").is_file());
    assert!(out.join("index.html").is_file());
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn a_compressed_movie_without_projectorrays_is_a_movie_failure() {
    let Some(input) = common::require_fixture("projector_d120_compressed.exe") else {
        return;
    };
    let out = tempdir("dcr");
    let s = pipeline::export_input(&request(&input, &out)).unwrap();
    let err = s.movies[0].outcome.as_ref().unwrap_err();
    assert!(err.contains("ProjectorRays is needed"), "{err}");
    assert_eq!(s.failed(), 1);
    assert!(s.viewer.is_err(), "nothing to show");
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn an_input_that_is_not_director_is_an_error() {
    let out = tempdir("notdirector");
    let f = out.join("notes.txt");
    std::fs::write(&f, "not a projector").unwrap();
    assert!(matches!(
        pipeline::export_input(&request(&f, &out.join("o"))),
        Err(Error::Unsupported(_))
    ));
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn the_viewer_can_be_turned_off() {
    let Some(input) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let out = tempdir("noviewer");
    let mut req = request(&input, &out);
    req.viewer = false;
    let s = pipeline::export_input(&req).unwrap();
    assert!(s.viewer.is_err());
    assert!(!out.join("index.html").exists());
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn each_exported_movie_keeps_a_playable_copy_of_itself() {
    let Some(input) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let out = tempdir("moviecopy");
    let s = pipeline::export_input(&request(&input, &out)).unwrap();
    let m = &s.movies[0];
    assert_eq!(
        m.movie_file.as_deref(),
        Some(out.join("movie/Vigilance 1.0_1.dxr").as_path())
    );
    let raw = std::fs::read(&input).unwrap();
    let e = revival_core::container::find_embedded(&raw)[0];
    let expected = revival_core::container::extract(&raw, &e).unwrap();
    assert_eq!(
        std::fs::read(m.movie_file.as_ref().unwrap()).unwrap(),
        expected
    );
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn linked_files_next_to_the_input_are_exported_with_it() {
    let Some(src) = common::require_sample("Multilingue/Titre.dir") else {
        return;
    };
    let proj = tempdir("linked-proj");
    std::fs::copy(&src, proj.join("Titre.dir")).unwrap();
    // the real linked sound, so the export reaches it by its recorded path
    let aif = common::require_sample("Multilingue/DATA/SONS/00_Prologue.aif").unwrap();
    std::fs::create_dir_all(proj.join("DATA/SONS")).unwrap();
    std::fs::copy(&aif, proj.join("DATA/SONS/00_Prologue.aif")).unwrap();
    let out = tempdir("linked-out");
    let input = proj.join("Titre.dir");
    let mut req = request(&input, &out);
    req.linking = Some(revival_core::pipeline::Linking::default());
    let summary = pipeline::export_input(&req).unwrap();
    let report = summary.movies[0].outcome.as_ref().unwrap();
    let row = report
        .rows
        .iter()
        .find(|r| r.name == "00_Prologue")
        .unwrap();
    assert_eq!(
        row.file.as_deref(),
        Some("linked/DATA/SONS/00_Prologue.wav"),
        "{row:?}"
    );
    assert!(out.join("linked/DATA/SONS/00_Prologue.wav").is_file());
    // without linking the same input only reports the path
    let out2 = tempdir("linked-off");
    let summary = pipeline::export_input(&request(&input, &out2)).unwrap();
    let report = summary.movies[0].outcome.as_ref().unwrap();
    let row = report
        .rows
        .iter()
        .find(|r| r.name == "00_Prologue")
        .unwrap();
    assert_eq!(row.status, "unsupported");
}

#[test]
fn the_linked_files_an_input_uses_are_listed_with_their_sizes() {
    let Some(src) = common::require_sample("Multilingue/Titre.dir") else {
        return;
    };
    let proj = tempdir("linked-list");
    std::fs::copy(&src, proj.join("Titre.dir")).unwrap();
    let input = proj.join("Titre.dir");
    let linking = revival_core::pipeline::Linking::default();
    assert!(
        pipeline::linked_files(&input, &linking).is_empty(),
        "nothing next to it yet"
    );
    std::fs::create_dir_all(proj.join("DATA/SONS")).unwrap();
    std::fs::write(proj.join("DATA/SONS/00_Prologue.aif"), b"12345").unwrap();
    assert_eq!(
        pipeline::linked_files(&input, &linking),
        vec![("DATA/SONS/00_Prologue.aif".to_owned(), 5)]
    );
}
