#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Container detection, embedded-movie discovery and extraction.

mod common;

use common::{require_fixture, require_sample};
use revival_core::Error;
use revival_core::container::{
    self, ContainerKind, Embedded, EmbeddedKind, Endian, extract, find_embedded,
};
use std::fs;

fn be32(d: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(d[at..at + 4].try_into().unwrap())
}

// ---------- Vigilance (Director 8, Mac OS 9 PPC data fork) ----------

#[test]
fn vigilance_is_detected_as_classic_mac_projector() {
    let Some(p) = require_sample("Vigilance 1.0.app") else {
        return;
    };
    let data = fs::read(p).unwrap();
    assert_eq!(container::detect(&data).unwrap(), ContainerKind::MacClassic);
}

#[test]
fn vigilance_has_exactly_one_embedded_big_endian_movie() {
    let Some(p) = require_sample("Vigilance 1.0.app") else {
        return;
    };
    let data = fs::read(p).unwrap();
    assert_eq!(
        find_embedded(&data),
        vec![Embedded {
            offset: 3_523_444,
            endian: Endian::Big,
            kind: EmbeddedKind::Movie
        }]
    );
}

#[test]
fn vigilance_movie_is_rewrapped_with_absolute_offsets() {
    let Some(p) = require_sample("Vigilance 1.0.app") else {
        return;
    };
    let data = fs::read(p).unwrap();
    let e = find_embedded(&data)[0];
    let movie = extract(&data, &e).unwrap();
    assert_eq!(movie.len(), data.len(), "whole container kept");
    assert_eq!(&movie[0..4], b"RIFX");
    assert_eq!(be32(&movie, 4) as usize, movie.len() - 8);
    assert_eq!(&movie[8..16], b"MV93imap");
    let mmap = be32(&movie, 24) as usize;
    assert_eq!(mmap, 3_523_488);
    assert_eq!(&movie[mmap..mmap + 4], b"mmap");
    assert_eq!(&movie[32..], &data[32..], "only the first 32 bytes change");
}

#[test]
fn vigilance_wrapped_in_macbinary_is_unwrapped() {
    let Some(p) = require_sample("Vigilance 1.0.app") else {
        return;
    };
    let data = fs::read(p).unwrap();
    let wrapped = macbinary(b"Vigilance 1.0", &data);
    assert_eq!(
        container::detect(&wrapped).unwrap(),
        ContainerKind::MacBinary
    );
    let inner = container::unwrap_macbinary(&wrapped).unwrap();
    assert_eq!(inner, &data[..]);
}

/// Minimal MacBinary II header (128 bytes) + data fork, padded to 128.
fn macbinary(name: &[u8], data_fork: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 128];
    h[1] = name.len() as u8;
    h[2..2 + name.len()].copy_from_slice(name);
    h[65..69].copy_from_slice(b"APPL");
    h[69..73].copy_from_slice(b"PJ93");
    h[83..87].copy_from_slice(&(data_fork.len() as u32).to_be_bytes());
    h[122] = 129;
    h[123] = 129;
    let crc = crc16_xmodem(&h[..124]);
    h[124..126].copy_from_slice(&crc.to_be_bytes());
    h.extend_from_slice(data_fork);
    h.resize(h.len().div_ceil(128) * 128, 0);
    h
}

fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

// ---------- fixtures: every container type, D4-D12 ----------

/// (fixture, container kind, embedded count, first kind, endian) -- from the
/// version-matrix spike (experiments/version-matrix/RESULTS.md).
const FIXTURES: &[(&str, ContainerKind, usize, EmbeddedKind, Endian)] = {
    use ContainerKind::*;
    use EmbeddedKind::*;
    use Endian::*;
    &[
        ("projector_d40_16bit.exe", WindowsExe, 17, Movie, Little),
        ("projector_d50_16bit.exe", WindowsExe, 1, Movie, Little),
        ("projector_d50_32bit.exe", WindowsExe, 1, Movie, Little),
        ("projector_d60_16bit.exe", WindowsExe, 1, Movie, Little),
        (
            "projector_d60_16bit_compressed.exe",
            WindowsExe,
            1,
            ShockwaveMovie,
            Little,
        ),
        ("projector_d60_32bit.exe", WindowsExe, 1, Movie, Little),
        ("projector_d70.exe", WindowsExe, 1, Movie, Little),
        ("projector_d80.exe", WindowsExe, 1, Movie, Little),
        ("projector_d90.exe", WindowsExe, 1, Movie, Little),
        ("projector_d100.exe", WindowsExe, 1, Movie, Little),
        ("projector_d115.exe", WindowsExe, 1, Movie, Little),
        ("projector_d120.exe", WindowsExe, 1, Movie, Little),
        (
            "projector_d120_compressed.exe",
            WindowsExe,
            1,
            ShockwaveMovie,
            Little,
        ),
        ("projector_d40_mac_68k.data", MacClassic, 1, Movie, Big),
        ("projector_d50_mac_68k.data", MacClassic, 1, Movie, Big),
        ("projector_d50_mac_fat.data", MacClassic, 1, Movie, Big),
        ("projector_d50_mac_ppc.data", MacClassic, 1, Movie, Big),
        ("projector_d60_mac_68k.data", MacClassic, 1, Movie, Big),
        ("projector_d60_mac_fat.data", MacClassic, 1, Movie, Big),
        ("projector_d60_mac_ppc.data", MacClassic, 1, Movie, Big),
        ("projector_d65_mac_fat.data", MacClassic, 1, Movie, Big),
        ("projector_d70_mac.data", MacClassic, 1, Movie, Big),
        (
            "projector_d70_mac_compressed.data",
            MacClassic,
            1,
            Movie,
            Big,
        ),
        ("projector_d80_mac.data", MacClassic, 1, Movie, Big),
        ("projector_d85_mac.data", MacClassic, 1, Movie, Big),
        (
            "projector_d100_mac_classic.data",
            MacClassic,
            1,
            Movie,
            Little,
        ),
        ("projector_d100_mac_osx.data", MacClassic, 1, Movie, Little),
        (
            "projector_d115_mac_intel.app",
            MacAppBundle,
            1,
            Movie,
            Little,
        ),
        (
            "projector_d115_mac_universal.app",
            MacAppBundle,
            1,
            Movie,
            Little,
        ),
    ]
};

#[test]
fn every_fixture_yields_the_expected_embedded_movies() {
    let mut checked = 0;
    for &(name, kind, count, first, endian) in FIXTURES {
        let Some(p) = require_fixture(name) else {
            continue;
        };
        let c = container::open(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(c.kind, kind, "{name}: container kind");
        let found = find_embedded(&c.data);
        assert_eq!(found.len(), count, "{name}: embedded count");
        assert_eq!((found[0].kind, found[0].endian), (first, endian), "{name}");
        for e in &found {
            let movie =
                extract(&c.data, e).unwrap_or_else(|err| panic!("{name}@{}: {err}", e.offset));
            let tag: &[u8] = if e.endian == Endian::Big {
                b"RIFX"
            } else {
                b"XFIR"
            };
            assert_eq!(&movie[0..4], tag, "{name}@{}", e.offset);
        }
        checked += 1;
    }
    eprintln!("checked {checked} of {} fixtures", FIXTURES.len());
}

// ---------- adversarial input ----------

#[test]
fn empty_and_tiny_inputs_are_unsupported_not_panics() {
    for data in [&b""[..], b"R", b"RIFX", b"PJ01"] {
        assert!(container::detect(data).is_err() || find_embedded(data).is_empty());
    }
    assert!(matches!(
        container::detect(b"hello world, not director"),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn movie_header_at_end_of_file_is_a_truncation_error() {
    let mut d = vec![0u8; 64];
    d.extend_from_slice(b"RIFX\0\0\0\x10MV93");
    let found = find_embedded(&d);
    assert_eq!(found.len(), 1);
    assert!(matches!(
        extract(&d, &found[0]),
        Err(Error::Truncated { .. })
    ));
}

#[test]
fn imap_pointing_outside_the_file_is_rejected() {
    let mut d = vec![0u8; 64];
    d.extend_from_slice(b"RIFX\0\0\0\x30MV93imap\0\0\0\x18\0\0\0\x01");
    d.extend_from_slice(&u32::MAX.to_be_bytes()); // mmap offset far past EOF
    d.extend_from_slice(&[0u8; 32]);
    let e = find_embedded(&d)[0];
    assert!(matches!(extract(&d, &e), Err(Error::Malformed(_))));
}

#[test]
fn imap_pointing_at_something_that_is_not_mmap_is_rejected() {
    let mut d = vec![0u8; 64];
    d.extend_from_slice(b"RIFX\0\0\0\x30MV93imap\0\0\0\x18\0\0\0\x01");
    d.extend_from_slice(&8u32.to_be_bytes()); // points into the zero padding
    d.extend_from_slice(&[0u8; 32]);
    let e = find_embedded(&d)[0];
    assert!(matches!(extract(&d, &e), Err(Error::Malformed(_))));
}

#[test]
fn shockwave_length_beyond_end_of_file_is_a_truncation_error() {
    let mut d = vec![0u8; 16];
    d.extend_from_slice(b"XFIR");
    d.extend_from_slice(&0x7fff_ffffu32.to_le_bytes());
    d.extend_from_slice(b"MDGF");
    d.extend_from_slice(&[0u8; 32]);
    let e = find_embedded(&d)[0];
    assert_eq!(e.kind, EmbeddedKind::ShockwaveMovie);
    assert!(matches!(extract(&d, &e), Err(Error::Truncated { .. })));
}

#[test]
fn macbinary_claiming_more_data_than_present_is_rejected() {
    let mut w = macbinary(b"x", b"PJ01 tiny");
    w[83..87].copy_from_slice(&1_000_000u32.to_be_bytes());
    let crc = crc16_xmodem(&w[..124]);
    w[124..126].copy_from_slice(&crc.to_be_bytes());
    assert!(matches!(
        container::unwrap_macbinary(&w),
        Err(Error::Truncated { .. })
    ));
}

#[test]
fn macbinary_with_bad_crc_is_not_detected_as_macbinary() {
    let mut w = macbinary(b"x", b"PJ01 tiny");
    w[124] ^= 0xff;
    assert_ne!(container::detect(&w).ok(), Some(ContainerKind::MacBinary));
}

#[cfg(unix)]
#[test]
fn app_bundle_executable_symlinked_outside_is_refused() {
    let base = std::env::temp_dir().join(format!("revival-bundle-{}", std::process::id()));
    let macos = base.join("Evil.app/Contents/MacOS");
    fs::create_dir_all(&macos).unwrap();
    fs::write(base.join("outside"), b"secret").unwrap();
    std::os::unix::fs::symlink(base.join("outside"), macos.join("Evil")).unwrap();
    let r = container::open(&base.join("Evil.app"));
    fs::remove_dir_all(&base).unwrap();
    assert!(matches!(r, Err(Error::Unsupported(_))), "{r:?}");
}

#[test]
fn app_bundle_without_executable_is_unsupported() {
    let base = std::env::temp_dir().join(format!("revival-empty-{}", std::process::id()));
    fs::create_dir_all(base.join("Empty.app/Contents/MacOS")).unwrap();
    let r = container::open(&base.join("Empty.app"));
    fs::remove_dir_all(&base).unwrap();
    assert!(matches!(r, Err(Error::Unsupported(_))));
}

#[test]
fn every_corpus_file_is_a_standalone_movie_extracted_unchanged() {
    let files = common::corpus_files();
    for p in &files {
        let c = container::open(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert_eq!(c.kind, ContainerKind::Standalone, "{}", p.display());
        let found = find_embedded(&c.data);
        assert_eq!(found.first().map(|e| e.offset), Some(0), "{}", p.display());
        let out = extract(&c.data, &found[0]).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert_eq!(out, c.data, "{}", p.display());
    }
    eprintln!("checked {} corpus files", files.len());
}

#[cfg(unix)]
#[test]
fn app_bundle_whose_macos_dir_is_a_symlink_outside_is_refused() {
    let base = std::env::temp_dir().join(format!("revival-bundle-dir-{}", std::process::id()));
    let outside = base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), b"PJ01 not yours").unwrap();
    fs::create_dir_all(base.join("Evil.app/Contents")).unwrap();
    std::os::unix::fs::symlink(&outside, base.join("Evil.app/Contents/MacOS")).unwrap();
    let r = container::open(&base.join("Evil.app"));
    fs::remove_dir_all(&base).unwrap();
    assert!(matches!(r, Err(Error::Unsupported(_))), "{r:?}");
}

#[cfg(unix)]
#[test]
fn app_bundle_whose_contents_dir_is_a_symlink_outside_is_refused() {
    let base = std::env::temp_dir().join(format!("revival-bundle-contents-{}", std::process::id()));
    let outside = base.join("outside");
    fs::create_dir_all(outside.join("MacOS")).unwrap();
    fs::write(outside.join("MacOS/secret"), b"PJ01 not yours").unwrap();
    fs::create_dir_all(base.join("Evil.app")).unwrap();
    std::os::unix::fs::symlink(&outside, base.join("Evil.app/Contents")).unwrap();
    let r = container::open(&base.join("Evil.app"));
    fs::remove_dir_all(&base).unwrap();
    assert!(matches!(r, Err(Error::Unsupported(_))), "{r:?}");
}

#[test]
fn a_standalone_movie_is_one_movie_even_if_its_data_looks_like_another() {
    let mut d = Vec::new();
    d.extend_from_slice(b"RIFX\0\0\0\0MV93imap");
    for v in [24u32, 1, 44, 1923, 0, 0, 0] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    d.extend_from_slice(b"mmap\0\0\0\0");
    d.extend_from_slice(&[0; 40]);
    d.extend_from_slice(b"RIFX\0\0\0\x10MV93 nested bytes in media data");
    let c = container::Container {
        kind: ContainerKind::Standalone,
        data: d,
    };
    assert_eq!(find_embedded(&c.data).len(), 2, "the raw scan sees both");
    let movies = container::movies(&c);
    assert_eq!(movies.len(), 1);
    assert_eq!(movies[0].offset, 0);
}
