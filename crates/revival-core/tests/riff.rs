#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Reading the chunk structure of uncompressed movies and casts (imap, mmap,
//! KEY*, CAS*), endian-aware, with bounded lengths.

mod common;

use common::{corpus_files, require_fixture, require_sample};
use revival_core::Error;
use revival_core::container::{self, EmbeddedKind, Endian, extract, find_embedded};
use revival_core::riff::{FourCC, Movie};
use std::collections::HashSet;
use std::fs;

fn vigilance_movie() -> Option<Vec<u8>> {
    let data = fs::read(require_sample("Vigilance 1.0.app")?).unwrap();
    let e = find_embedded(&data)[0];
    Some(extract(&data, &e).unwrap())
}

#[test]
fn fourcc_displays_as_text() {
    assert_eq!(FourCC(*b"CASt").to_string(), "CASt");
    assert_eq!(FourCC(*b"snd ").to_string(), "snd ");
    assert_eq!(FourCC([0, b'A', 0xff, b'B']).to_string(), "\\x00A\\xffB");
}

// ---------- Vigilance golden values (independently counted by ProjectorRays) ----------

#[test]
fn vigilance_movie_header_and_counts() {
    let Some(bytes) = vigilance_movie() else {
        return;
    };
    let m = Movie::parse(&bytes).unwrap();
    assert_eq!(m.endian, Endian::Big);
    assert_eq!(m.form, FourCC(*b"MV93"));
    assert_eq!(m.ids_of(FourCC(*b"CASt")).count(), 3682);
    assert_eq!(m.ids_of(FourCC(*b"BITD")).count(), 3468);
    assert_eq!(m.ids_of(FourCC(*b"CLUT")).count(), 1);
}

#[test]
fn vigilance_has_nine_cast_libraries_of_known_sizes() {
    let Some(bytes) = vigilance_movie() else {
        return;
    };
    let m = Movie::parse(&bytes).unwrap();
    let mut sizes: Vec<usize> = m
        .cast_lists()
        .unwrap()
        .iter()
        .map(|c| c.members.len())
        .collect();
    sizes.sort_unstable();
    assert_eq!(sizes, vec![18, 31, 76, 143, 161, 179, 216, 1345, 1530]);
}

#[test]
fn vigilance_bitmaps_hang_off_cast_members_in_the_key_table() {
    let Some(bytes) = vigilance_movie() else {
        return;
    };
    let m = Movie::parse(&bytes).unwrap();
    let key = m.key_table().unwrap();
    let bitd: Vec<_> = key
        .iter()
        .filter(|k| k.fourcc == FourCC(*b"BITD"))
        .collect();
    assert_eq!(bitd.len(), 3468);
    for k in bitd {
        assert_eq!(m.entry(k.parent as usize).unwrap().fourcc, FourCC(*b"CASt"));
        assert_eq!(
            m.entry(k.section as usize).unwrap().fourcc,
            FourCC(*b"BITD")
        );
    }
}

#[test]
fn vigilance_chunk_bytes_are_bounded_and_tagged() {
    let Some(bytes) = vigilance_movie() else {
        return;
    };
    let m = Movie::parse(&bytes).unwrap();
    let id = m.ids_of(FourCC(*b"CLUT")).next().unwrap();
    let clut = m.chunk(id).unwrap();
    assert_eq!(clut.len(), 1536, "256 colours x 6 bytes");
    assert_eq!(&clut[..6], &[0xff; 6], "palette entry 0 is white");
}

// ---------- consistency across every real movie we have ----------

fn check_consistency(name: &str, bytes: &[u8]) {
    let m = Movie::parse(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let casts: HashSet<usize> = m.ids_of(FourCC(*b"CASt")).collect();
    for k in m
        .key_table()
        .unwrap_or_else(|e| panic!("{name}: KEY*: {e}"))
    {
        assert!(
            m.entry(k.section as usize).is_some(),
            "{name}: KEY* section {} out of range",
            k.section
        );
    }
    for list in m
        .cast_lists()
        .unwrap_or_else(|e| panic!("{name}: CAS*: {e}"))
    {
        for &id in list.members.iter().filter(|&&id| id != 0) {
            assert!(
                casts.contains(&(id as usize)),
                "{name}: CAS* entry {id} is not a CASt"
            );
        }
    }
}

#[test]
fn every_corpus_movie_is_internally_consistent() {
    let files = corpus_files();
    let mut checked = 0;
    for p in &files {
        let data = fs::read(p).unwrap();
        if find_embedded(&data)[0].kind == EmbeddedKind::ShockwaveMovie {
            continue; // compressed: decompressed by ProjectorRays, not read directly
        }
        check_consistency(&p.display().to_string(), &data);
        checked += 1;
    }
    eprintln!(
        "checked {checked} uncompressed corpus files of {}",
        files.len()
    );
}

#[test]
fn every_fixture_movie_is_internally_consistent() {
    let names = [
        "projector_d40_16bit.exe",
        "projector_d50_32bit.exe",
        "projector_d85_mac.data",
        "projector_d120.exe",
        "projector_d115_mac_intel.app",
    ];
    for name in names {
        let Some(p) = require_fixture(name) else {
            continue;
        };
        let c = container::open(&p).unwrap();
        for e in find_embedded(&c.data)
            .iter()
            .filter(|e| e.kind == EmbeddedKind::Movie)
        {
            let movie = extract(&c.data, e).unwrap();
            check_consistency(&format!("{name}@{}", e.offset), &movie);
        }
    }
}

// ---------- adversarial ----------

/// A minimal valid big-endian movie: header, imap, mmap with `entries`.
fn synthetic(entries: &[(&[u8; 4], u32, u32)], extra: &[u8]) -> Vec<u8> {
    // imap chunk: tag, len 24, body (version 1, mmap offset, 1923, 3 reserved)
    let mmap_off = 12 + 8 + 24u32;
    let mut d = Vec::new();
    d.extend_from_slice(b"RIFX\0\0\0\0MV93imap");
    for v in [24, 1, mmap_off, 1923, 0, 0, 0] {
        d.extend_from_slice(&u32::to_be_bytes(v));
    }
    // mmap chunk: tag, len, then header (u16 hdrlen=24, u16 entrylen=20, i32 max, i32 used, i32 junk, i32 dead, i32 free)
    let n = entries.len() as u32;
    let body_len = 24 + 20 * n;
    d.extend_from_slice(b"mmap");
    d.extend_from_slice(&body_len.to_be_bytes());
    d.extend_from_slice(&[0, 24, 0, 20]);
    for v in [n, n, u32::MAX, u32::MAX, u32::MAX] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    for (tag, len, off) in entries {
        d.extend_from_slice(&tag[..]);
        d.extend_from_slice(&len.to_be_bytes());
        d.extend_from_slice(&off.to_be_bytes());
        d.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    }
    d.extend_from_slice(extra);
    let total = (d.len() - 8) as u32;
    d[4..8].copy_from_slice(&total.to_be_bytes());
    d
}

#[test]
fn synthetic_movie_parses() {
    let base = 44 + 8 + 24 + 20 * 3;
    let d = synthetic(
        &[
            (b"RIFX", 0, 0),
            (b"imap", 24, 12),
            (b"STXT", 4, base as u32),
        ],
        &[b"STXT".as_slice(), &[0, 0, 0, 4], b"abcd"].concat(),
    );
    let m = Movie::parse(&d).unwrap();
    assert_eq!(m.chunk(2).unwrap(), b"abcd");
}

#[test]
fn chunk_pointing_past_the_end_is_an_error() {
    let d = synthetic(
        &[(b"RIFX", 0, 0), (b"imap", 24, 12), (b"STXT", 4, 1_000_000)],
        &[],
    );
    let m = Movie::parse(&d).unwrap();
    assert!(matches!(
        m.chunk(2),
        Err(Error::Truncated { .. } | Error::Malformed(_))
    ));
}

#[test]
fn chunk_whose_header_disagrees_with_the_map_is_an_error() {
    let base = (44 + 8 + 24 + 20 * 3) as u32;
    let d = synthetic(
        &[(b"RIFX", 0, 0), (b"imap", 24, 12), (b"STXT", 4, base)],
        &[b"BITD".as_slice(), &[0, 0, 0, 4], b"abcd"].concat(),
    );
    let m = Movie::parse(&d).unwrap();
    assert!(matches!(m.chunk(2), Err(Error::Malformed(_))));
}

#[test]
fn chunk_length_disagreeing_with_the_map_is_an_error() {
    let base = (44 + 8 + 24 + 20 * 3) as u32;
    let d = synthetic(
        &[(b"RIFX", 0, 0), (b"imap", 24, 12), (b"STXT", 4, base)],
        &[b"STXT".as_slice(), &[0, 0, 0, 9], b"abcd"].concat(),
    );
    let m = Movie::parse(&d).unwrap();
    assert!(matches!(m.chunk(2), Err(Error::Malformed(_))));
}

#[test]
fn absurd_entry_count_is_rejected_without_allocating() {
    let mut d = synthetic(&[(b"RIFX", 0, 0)], &[]);
    // used-entry count of the mmap header: mmap at 44, + tag/len 8, + 8
    d[60..64].copy_from_slice(&0x7fff_ffffu32.to_be_bytes());
    match Movie::parse(&d) {
        Err(Error::Malformed(m)) => assert!(m.contains("do not fit"), "{m}"),
        other => panic!("expected the entry-count bound to reject it, got {other:?}"),
    }
}

#[test]
fn unknown_chunk_id_is_none_not_a_panic() {
    let d = synthetic(&[(b"RIFX", 0, 0)], &[]);
    let m = Movie::parse(&d).unwrap();
    assert!(m.entry(99).is_none());
    assert!(m.chunk(99).is_err());
}

#[test]
fn shockwave_and_garbage_are_unsupported() {
    assert!(matches!(
        Movie::parse(b"XFIR\0\0\0\0MDGF"),
        Err(Error::Unsupported(_))
    ));
    assert!(Movie::parse(b"").is_err());
    assert!(Movie::parse(b"RIFX\0\0\0\x04MV93").is_err());
}
