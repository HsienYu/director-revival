#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The playable layout of a project: its movies side by side, its linked
//! media at their original places (converted), and links.json mapping each
//! recorded path to them.

mod common;

use revival_core::play::{link_key, mp4_info};
use std::path::PathBuf;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-play-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

#[test]
fn link_keys_ignore_case_accents_and_cd_rom_suffixes() {
    assert_eq!(
        link_key("DATA/SONS/00_Prologue.aif").as_deref(),
        Some("data/sons/00_prologue.aif")
    );
    assert_eq!(
        link_key("DATA/SONS/00_PROLOGUE.AIF;1").as_deref(),
        Some("data/sons/00_prologue.aif")
    );
    assert_eq!(
        link_key("DATA/e\u{301}te\u{301}.aif"),
        link_key("data/\u{e9}t\u{e9}.aif")
    );
    assert_eq!(
        link_key("DATA\\SONS\\x.aif").as_deref(),
        Some("data/sons/x.aif")
    );
    for bad in [
        "",
        "../x.aif",
        "DATA/../x",
        "a//b",
        "/abs/x",
        "a/./b",
        "x\0y",
    ] {
        assert_eq!(link_key(bad), None, "{bad:?}");
    }
}

#[test]
fn mp4_duration_and_size_come_from_the_file_headers() {
    let Some(c) = revival_core::video::VideoConverter::locate() else {
        eprintln!("SKIP: no trusted ffmpeg");
        return;
    };
    let dir = tmp("mp4");
    let clip = dir.join("clip.mov");
    assert!(
        std::process::Command::new(&c.binary)
            .args([
                "-hide_banner",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=64x48:rate=10",
                "-t",
                "2",
                "-c:v",
                "mpeg4"
            ])
            .arg(&clip)
            .status()
            .unwrap()
            .success()
    );
    let out = dir.join("clip.mp4");
    c.convert(&clip, &out).unwrap();
    let info = mp4_info(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!((info.width, info.height), (64, 48));
    assert!(
        (info.duration_ticks as i64 - 120).abs() <= 1,
        "2 s = 120 ticks, got {}",
        info.duration_ticks
    );
}

#[test]
fn broken_mp4_headers_give_nothing_not_a_panic() {
    assert!(mp4_info(b"").is_none());
    assert!(mp4_info(b"\0\0\0\x08ftyp").is_none());
    // a box claiming to be larger than the file
    let mut b = b"\xff\xff\xff\xffmoov".to_vec();
    b.extend([0u8; 32]);
    assert!(mp4_info(&b).is_none());
    // a box of size 0 (to the end) and 1 (64-bit size) with nonsense
    assert!(mp4_info(b"\0\0\0\0moov\0\0\0\0").is_none());
    assert!(mp4_info(b"\0\0\0\x01moov\xff\xff\xff\xff\xff\xff\xff\xff").is_none());
}

#[test]
fn le_papillon_gets_a_playable_layout() {
    use revival_core::pipeline::{self, Linking, ProjectRequest};
    let Some(root) = common::require_sample("Multilingue") else {
        return;
    };
    let video = revival_core::video::VideoConverter::locate();
    let out = tmp("papillon");
    let req = ProjectRequest {
        root: &root,
        title: None,
        out_dir: &out,
        options: Default::default(),
        decompiler: None,
        linking: Some(Linking {
            root: None,
            video: video.clone(),
        }),
    };
    pipeline::export_project(&req).unwrap();
    let play = out.join("play");
    for m in ["Menu.dir", "Titre.dir", "Papillon.dir"] {
        assert!(play.join(m).is_file(), "{m}");
    }
    let json = std::fs::read_to_string(play.join("links.json")).unwrap();
    assert!(
        json.contains("\"start\": \"Menu.dir\""),
        "the projector starts with Menu: {json:.300}"
    );
    assert!(
        json.contains("\"data/sons/00_prologue.aif\""),
        "{json:.300}"
    );
    assert!(json.contains("\"DATA/SONS/00_Prologue.wav\""));
    assert!(play.join("DATA/SONS/00_Prologue.wav").is_file());
    if video.is_some() {
        assert!(play.join("DATA/VIDEOS/00_Prologue.mp4").is_file());
        // 73.56 s at 60 ticks a second
        assert!(json.contains("\"duration_ticks\": 441"), "{json:.600}");
    }
    // everything in play/ is a regular file inside it
    fn walk(d: &std::path::Path, root: &std::path::Path) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let m = std::fs::symlink_metadata(e.path()).unwrap();
            assert!(!m.file_type().is_symlink(), "{}", e.path().display());
            assert!(e.path().canonicalize().unwrap().starts_with(root));
            if m.is_dir() {
                walk(&e.path(), root);
            }
        }
    }
    walk(&play, &play.canonicalize().unwrap());
}
