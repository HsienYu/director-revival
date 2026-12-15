#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Linked QuickTime/AVI video to H.264 MP4 through a sandboxed ffmpeg.

use revival_core::video::VideoConverter;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "revival-video-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// The converter, or `None` (a skip) when no trusted ffmpeg is installed.
fn converter() -> Option<VideoConverter> {
    let c = VideoConverter::locate();
    if c.is_none() {
        assert!(
            std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() != Ok("1"),
            "no trusted ffmpeg and REVIVAL_REQUIRE_SAMPLES=1"
        );
        eprintln!("SKIP: no trusted ffmpeg");
    }
    c
}

/// A one-second test clip made by ffmpeg itself (test setup, outside the sandbox).
fn clip(c: &VideoConverter, dir: &Path) -> PathBuf {
    let p = dir.join("clip.mov");
    let ok = Command::new(&c.binary)
        .args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("testsrc=size=64x48:rate=10")
        .args(["-t", "1", "-c:v", "mpeg4"])
        .arg(&p)
        .status()
        .unwrap()
        .success();
    assert!(ok, "making the test clip");
    p
}

fn probe(c: &VideoConverter, f: &Path) -> String {
    let ffprobe = c.binary.with_file_name("ffprobe");
    let out = Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
        .arg("stream=codec_name,width,height:format=duration")
        .args(["-of", "csv=p=0"])
        .arg(f)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).replace('\n', ",")
}

#[test]
fn a_clip_becomes_an_h264_mp4() {
    let Some(c) = converter() else { return };
    let dir = tmp("ok");
    let input = clip(&c, &dir);
    let out = dir.join("out/clip.mp4");
    c.convert(&input, &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp", "an MP4 file");
    let p = probe(&c, &out);
    assert!(p.starts_with("h264,64,48"), "{p}");
}

#[test]
fn garbage_input_fails_and_writes_nothing() {
    let Some(c) = converter() else { return };
    let dir = tmp("bad");
    let input = dir.join("bad.mov");
    std::fs::write(&input, b"not a movie at all").unwrap();
    let out = dir.join("bad.mp4");
    assert!(c.convert(&input, &out).is_err());
    assert!(!out.exists());
}

#[test]
fn an_existing_output_is_not_overwritten() {
    let Some(c) = converter() else { return };
    let dir = tmp("exists");
    let input = clip(&c, &dir);
    let out = dir.join("taken.mp4");
    std::fs::write(&out, b"keep").unwrap();
    assert!(c.convert(&input, &out).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), b"keep");
}

#[test]
fn an_untrusted_binary_is_never_used() {
    // a world-writable "ffmpeg" given explicitly is refused
    let dir = tmp("untrusted");
    let fake = dir.join("ffmpeg");
    std::fs::write(&fake, b"#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o777)).unwrap();
    }
    assert!(VideoConverter::locate_from(Some(&fake), &[]).is_none());
    assert!(VideoConverter::locate_from(None, &[fake.as_path()]).is_none());
}

#[test]
fn le_papillons_sorenson_video_converts_at_full_length() {
    let Some(c) = converter() else { return };
    let Some(input) = common::require_sample("Multilingue/DATA/VIDEOS/00_Prologue.mov") else {
        return;
    };
    let out = tmp("svq3").join("00_Prologue.mp4");
    c.convert(&input, &out).unwrap();
    let p = probe(&c, &out);
    let mut f = p.split(',');
    assert_eq!(
        (f.next(), f.next(), f.next()),
        (Some("h264"), Some("384"), Some("288")),
        "{p}"
    );
    let secs: f64 = f.find(|s| !s.is_empty()).unwrap().parse().unwrap();
    assert!((secs - 73.56).abs() < 0.2, "{secs}");
}

#[test]
fn homebrew_style_admin_group_folders_are_accepted_others_not() {
    // Homebrew's Cellar is group-writable by admin; any other group-writable
    // folder above the binary still makes it untrusted
    use std::os::unix::fs::PermissionsExt;
    let make = |group: &str| -> Option<PathBuf> {
        let dir = tmp(&format!("grp-{group}"));
        let cellar = dir.join("Cellar");
        std::fs::create_dir_all(cellar.join("ffmpeg/bin")).unwrap();
        let bin = cellar.join("ffmpeg/bin/ffmpeg");
        std::fs::write(&bin, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ok = Command::new("/usr/bin/chgrp")
            .arg(group)
            .arg(&cellar)
            .status()
            .ok()?
            .success();
        if !ok {
            return None;
        }
        std::fs::set_permissions(&cellar, std::fs::Permissions::from_mode(0o775)).unwrap();
        Some(bin)
    };
    if let Some(bin) = make("admin") {
        assert!(
            VideoConverter::locate_from(Some(&bin), &[]).is_some(),
            "admin group-writable"
        );
    } else {
        eprintln!("SKIP: not in the admin group");
    }
    let staff = make("staff").unwrap();
    assert!(
        VideoConverter::locate_from(Some(&staff), &[]).is_none(),
        "staff group-writable"
    );
}

#[test]
fn bundled_tools_come_before_homebrew() {
    use revival_core::decompiler::bundled_candidates;
    use std::os::unix::fs::PermissionsExt;
    let dir = tmp("bundle");
    let macos = dir.join("Some App.app/Contents/MacOS");
    let brew = dir.join("brew");
    for d in [&macos, &brew] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("ffmpeg"), b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(d.join("ffmpeg"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let exe = macos.join("revival-app");
    let mut list = bundled_candidates(Some(&exe), "ffmpeg");
    list.push(brew.join("ffmpeg"));
    let refs: Vec<&Path> = list.iter().map(PathBuf::as_path).collect();
    let found = VideoConverter::locate_from(None, &refs).unwrap();
    assert_eq!(found.binary, macos.join("ffmpeg"));
    // a tampered (world-writable) bundled tool is passed over
    std::fs::set_permissions(macos.join("ffmpeg"), std::fs::Permissions::from_mode(0o777)).unwrap();
    let found = VideoConverter::locate_from(None, &refs).unwrap();
    assert_eq!(found.binary, brew.join("ffmpeg"));
    assert!(bundled_candidates(None, "ffmpeg").is_empty());
}
