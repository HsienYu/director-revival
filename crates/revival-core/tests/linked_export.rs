#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Exporting linked media: sounds and videos kept next to the movie.

mod common;

use revival_core::export::{self, LinkContext, Options, Row};
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-lexp-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// A tiny valid AIFF: mono, 16-bit, 8000 Hz, two samples.
fn tiny_aiff() -> Vec<u8> {
    let mut comm = Vec::new();
    comm.extend_from_slice(&1u16.to_be_bytes());
    comm.extend_from_slice(&2u32.to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    comm.extend_from_slice(&[0x40, 0x0B, 0xFA, 0, 0, 0, 0, 0, 0, 0]); // 8000.0
    let mut body = b"AIFF".to_vec();
    body.extend_from_slice(b"COMM");
    body.extend_from_slice(&(comm.len() as u32).to_be_bytes());
    body.extend(comm);
    body.extend_from_slice(b"SSND");
    body.extend_from_slice(&12u32.to_be_bytes());
    body.extend_from_slice(&[0; 8]);
    body.extend_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    let mut out = b"FORM".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend(body);
    out
}

/// Titre.dir copied into a fresh project folder, or `None` (a skip).
fn titre_project(tag: &str) -> Option<(PathBuf, Vec<u8>)> {
    let src = common::require_sample("Multilingue/Titre.dir")?;
    let proj = tmp(tag);
    let data = std::fs::read(src).unwrap();
    std::fs::write(proj.join("Titre.dir"), &data).unwrap();
    Some((proj, data))
}

fn ctx(proj: &Path) -> Options {
    Options {
        linked: Some(LinkContext {
            movie_dir: proj.to_path_buf(),
            root: proj.to_path_buf(),
            video: None,
        }),
        ..Options::default()
    }
}

fn row<'r>(rows: &'r [Row], name: &str) -> &'r Row {
    rows.iter().find(|r| r.name == name).unwrap()
}

#[test]
fn a_linked_sound_next_to_the_movie_is_exported_as_wav() {
    let Some((proj, data)) = titre_project("found") else {
        return;
    };
    std::fs::create_dir_all(proj.join("DATA/SONS")).unwrap();
    std::fs::write(proj.join("DATA/SONS/00_Prologue.aif"), tiny_aiff()).unwrap();
    let out = tmp("found-out");
    let report = export::export_movie(&data, &out, &ctx(&proj)).unwrap();
    let r = row(&report.rows, "00_Prologue");
    assert_eq!(r.status, "exported", "{r:?}");
    assert_eq!(r.file.as_deref(), Some("linked/DATA/SONS/00_Prologue.wav"));
    assert!(r.note.contains("DATA/SONS/00_Prologue.aif"), "{}", r.note);
    let wav = std::fs::read(out.join("linked/DATA/SONS/00_Prologue.wav")).unwrap();
    assert_eq!(&wav[0..4], b"RIFF");
    let map = std::fs::read_to_string(out.join("linked/map.json")).unwrap();
    assert!(map.contains("PC:DATA:SONS:00_Prologue.aif"), "{map}");
    assert!(map.contains("linked/DATA/SONS/00_Prologue.wav"), "{map}");
}

#[test]
fn a_missing_linked_file_is_reported_with_its_recorded_path() {
    let Some((proj, data)) = titre_project("missing") else {
        return;
    };
    let out = tmp("missing-out");
    let report = export::export_movie(&data, &out, &ctx(&proj)).unwrap();
    let r = row(&report.rows, "00_Prologue");
    assert_eq!(r.status, "unsupported");
    assert!(
        r.note.contains("not found") && r.note.contains("00_Prologue.aif"),
        "{}",
        r.note
    );
    let map = std::fs::read_to_string(out.join("linked/map.json")).unwrap();
    assert!(map.contains("null"), "missing files map to null: {map}");
}

#[test]
fn without_a_link_context_the_path_is_only_reported() {
    let Some((proj, data)) = titre_project("off") else {
        return;
    };
    std::fs::create_dir_all(proj.join("DATA/SONS")).unwrap();
    std::fs::write(proj.join("DATA/SONS/00_Prologue.aif"), tiny_aiff()).unwrap();
    let out = tmp("off-out");
    let report = export::export_movie(&data, &out, &Options::default()).unwrap();
    let r = row(&report.rows, "00_Prologue");
    assert_eq!(r.status, "unsupported");
    assert!(r.note.starts_with("linked external file:"), "{}", r.note);
    assert!(!out.join("linked").exists());
}

#[test]
fn a_linked_file_that_is_not_media_is_not_copied() {
    // a file with the right name but the wrong content is refused, not copied
    let Some((proj, data)) = titre_project("garbage") else {
        return;
    };
    std::fs::create_dir_all(proj.join("DATA/SONS")).unwrap();
    std::fs::write(proj.join("DATA/SONS/00_Prologue.aif"), b"not a sound").unwrap();
    let out = tmp("garbage-out");
    let report = export::export_movie(&data, &out, &ctx(&proj)).unwrap();
    let r = row(&report.rows, "00_Prologue");
    assert_eq!(r.status, "unsupported", "{r:?}");
    assert!(!out.join("linked/DATA/SONS/00_Prologue.wav").exists());
}

#[test]
fn le_papillon_exports_every_linked_sound_and_video() {
    let Some(src) = common::require_sample("Multilingue/Papillon.dir") else {
        return;
    };
    let proj = src.parent().unwrap();
    let data = std::fs::read(&src).unwrap();
    let video = revival_core::video::VideoConverter::locate();
    let out = tmp("papillon");
    let opts = Options {
        linked: Some(LinkContext {
            movie_dir: proj.to_path_buf(),
            root: proj.to_path_buf(),
            video: video.clone(),
        }),
        ..Options::default()
    };
    let report = export::export_movie(&data, &out, &opts).unwrap();
    let linked: Vec<&Row> = report
        .rows
        .iter()
        .filter(|r| r.note.contains("linked"))
        .collect();
    let wav = linked
        .iter()
        .filter(|r| r.file.as_deref().is_some_and(|f| f.ends_with(".wav")))
        .count();
    let mp4 = linked
        .iter()
        .filter(|r| r.file.as_deref().is_some_and(|f| f.ends_with(".mp4")))
        .count();
    eprintln!("{} linked rows: {wav} WAV, {mp4} MP4", linked.len());
    assert_eq!(linked.len(), 69, "every linked member has a row about it");
    assert!(wav >= 47, "{wav} sounds");
    if video.is_some() {
        assert_eq!(mp4, 22, "every video converted");
    }
    for r in &linked {
        assert!(r.status == "exported", "{r:?}");
    }
}
