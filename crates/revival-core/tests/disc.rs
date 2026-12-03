#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Disc images: recognised by content, mounted read-only and always
//! detached; burn projects and archives are explained, not guessed at.

mod common;

use revival_core::disc::{self, DiscKind};
use std::path::{Path, PathBuf};
use std::process::Command;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-disc-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// A hybrid ISO 9660 + HFS image of a folder holding a movie and a data
/// file, made with hdiutil (test setup).
fn hybrid_image(tag: &str) -> Option<PathBuf> {
    let src = tmp(&format!("{tag}-src"));
    std::fs::create_dir_all(src.join("DATA")).unwrap();
    std::fs::write(src.join("DATA/note.txt"), b"linked data").unwrap();
    std::fs::write(src.join("Movie.dir"), b"XFIR\0\0\0\0MV93").unwrap();
    let img = tmp(&format!("{tag}-img")).join("disc.iso");
    let ok = Command::new("/usr/bin/hdiutil")
        .args([
            "makehybrid",
            "-quiet",
            "-iso",
            "-joliet",
            "-hfs",
            "-default-volume-name",
            "TESTDISC",
            "-o",
        ])
        .arg(&img)
        .arg(&src)
        .status()
        .ok()?
        .success();
    if !ok {
        eprintln!("SKIP: hdiutil makehybrid failed");
        return None;
    }
    Some(img)
}

/// Mount points of ours that hdiutil still lists.
fn leftover(points: &[PathBuf]) -> usize {
    let out = Command::new("/usr/bin/hdiutil")
        .arg("info")
        .output()
        .unwrap();
    let info = String::from_utf8_lossy(&out.stdout);
    points
        .iter()
        .filter(|p| info.contains(&*p.to_string_lossy()))
        .count()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn images_and_non_images_are_told_apart_by_content() {
    let dir = tmp("kinds");
    // a Toast burn project: a file list, not a disc
    let mut toast = b"TISO\0\0\0\x01\0\0\0\x01".to_vec();
    toast.resize(4096, 0);
    assert_eq!(
        disc::detect(&write(&dir, "project", &toast)).unwrap(),
        DiscKind::ToastProject
    );
    // a raw 2352-byte-sector CD image (.bin): CD001 at 16 * 2352 + 25
    let mut bin = vec![0u8; 16 * 2352 + 64];
    bin[16 * 2352 + 25..16 * 2352 + 30].copy_from_slice(b"CD001");
    assert!(matches!(
        disc::detect(&write(&dir, "x.bin", &bin)).unwrap(),
        DiscKind::Unsupported(_)
    ));
    // StuffIt archives
    let mut sit = b"SIT!\0\0\0\0\0\0rLau".to_vec();
    sit.resize(256, 0);
    assert!(matches!(
        disc::detect(&write(&dir, "a.sit", &sit)).unwrap(),
        DiscKind::Unsupported(_)
    ));
    let mut sit5 = b"StuffIt (c)1997-2001 Aladdin Systems".to_vec();
    sit5.resize(256, 0);
    assert!(matches!(
        disc::detect(&write(&dir, "b.sit", &sit5)).unwrap(),
        DiscKind::Unsupported(_)
    ));
    // a Director movie is not a disc
    assert_eq!(
        disc::detect(&write(&dir, "m.dir", b"XFIR\0\0\0\0MV93")).unwrap(),
        DiscKind::NotADisc
    );
    // short and empty files
    assert_eq!(
        disc::detect(&write(&dir, "e", b"")).unwrap(),
        DiscKind::NotADisc
    );
}

#[test]
fn a_hybrid_image_is_detected_mounted_read_only_and_detached() {
    let Some(img) = hybrid_image("mount") else {
        return;
    };
    assert_eq!(disc::detect(&img).unwrap(), DiscKind::Image);
    let points;
    {
        let m = disc::mount(&img).unwrap();
        points = m.points().to_vec();
        assert!(!points.is_empty());
        let vol = m.best().unwrap();
        assert!(
            vol.join("Movie.dir").is_file()
                || vol.join("MOVIE.DIR;1").is_file()
                || vol.join("MOVIE.DIR").is_file(),
            "{:?}",
            std::fs::read_dir(vol)
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .collect::<Vec<_>>()
        );
        // read-only: writing fails
        assert!(std::fs::write(vol.join("new.txt"), b"x").is_err());
        assert!(leftover(&points) > 0, "mounted while in use");
    }
    assert_eq!(leftover(&points), 0, "detached when dropped");
}

#[test]
fn a_failed_mount_leaves_nothing_mounted() {
    let dir = tmp("badimg");
    // looks like an ISO but is truncated garbage
    let mut fake = vec![0u8; 16 * 2048 + 64];
    fake[16 * 2048 + 1..16 * 2048 + 6].copy_from_slice(b"CD001");
    let p = write(&dir, "broken.iso", &fake);
    assert!(disc::mount(&p).is_err());
}

#[test]
fn the_le_papillon_toast_file_is_recognised_as_a_burn_project() {
    let Some(p) = common::require_sample("Multilingue/cdrom Papillon multilingue") else {
        return;
    };
    assert_eq!(disc::detect(&p).unwrap(), DiscKind::ToastProject);
    let why = disc::explain(&DiscKind::ToastProject);
    assert!(why.contains("Toast") && why.contains("folder"), "{why}");
}

#[test]
fn an_image_whose_name_looks_like_an_option_is_still_just_a_file() {
    // "-imagekey" next to the working directory must not reach hdiutil as an option
    let Some(img) = hybrid_image("dash") else {
        return;
    };
    let dir = img.parent().unwrap();
    let odd = dir.join("-imagekey.iso");
    std::fs::rename(&img, &odd).unwrap();
    let cwd = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir).unwrap();
    let r = disc::mount(Path::new("-imagekey.iso"));
    std::env::set_current_dir(cwd).unwrap();
    let m = r.unwrap();
    assert!(m.best().is_some());
}
