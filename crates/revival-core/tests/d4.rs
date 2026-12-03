#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Director 4 movies: version detection, the D4 CASt layout and D4 media.

mod common;

use revival_core::bitmap::{self, BitmapInfo, PaletteRef};
use revival_core::cast::{self, MemberKind};
use revival_core::container::{self, EmbeddedKind, extract};
use revival_core::riff::Movie;

fn corpus(file: &str) -> Option<Vec<u8>> {
    let p = common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with(file))?;
    Some(std::fs::read(p).unwrap())
}

#[test]
fn director_versions_are_read_from_the_config_chunk() {
    if let Some(d) = corpus("director-tests/saving/bitmap_d4_mac.dir") {
        assert_eq!(
            Movie::parse(&d).unwrap().director_version().unwrap() / 100,
            4
        );
    }
    if let Some(d) = corpus("director-tests/saving/bitmap_d5_mac.dir") {
        assert_eq!(
            Movie::parse(&d).unwrap().director_version().unwrap() / 100,
            5
        );
    }
    let Some(p) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let raw = std::fs::read(p).unwrap();
    let movie = extract(&raw, &container::find_embedded(&raw)[0]).unwrap();
    assert_eq!(Movie::parse(&movie).unwrap().director_version(), Some(800));
}

#[test]
fn d4_members_have_kinds_names_and_data() {
    let Some(d) = corpus("director-tests/saving/bitmap_d4_mac.dir") else {
        return;
    };
    let movie = Movie::parse(&d).unwrap();
    let members = cast::members(&movie).unwrap();
    let kinds: Vec<_> = members.iter().map(|m| (m.number, m.kind)).collect();
    assert_eq!(
        kinds,
        [
            (1, MemberKind::Bitmap),
            (2, MemberKind::Button),
            (3, MemberKind::Button),
            (4, MemberKind::Bitmap),
            (5, MemberKind::Script)
        ]
    );
    assert!(!members[0].specific.is_empty());
    assert!(members.iter().all(|m| m.kind != MemberKind::Unparsed));
}

#[test]
fn d4_bitmap_header_has_no_palette_cast_field() {
    let Some(d) = corpus("director-tests/saving/bitmap_d4_win.dir") else {
        return;
    };
    let movie = Movie::parse(&d).unwrap();
    let members = cast::members(&movie).unwrap();
    let info = BitmapInfo::parse_for(&members[0]).unwrap();
    assert_eq!(
        (info.width, info.height, info.bpp, info.pitch),
        (109, 107, 8, 110)
    );
    assert_eq!(
        info.palette,
        PaletteRef::Builtin(-101),
        "System Win (Director 4)"
    );
}

#[test]
fn every_d4_bitmap_in_the_corpora_and_fixtures_decodes() {
    let mut movies: Vec<(String, Vec<u8>)> = Vec::new();
    for p in common::corpus_files() {
        let d = std::fs::read(&p).unwrap();
        if Movie::parse(&d)
            .ok()
            .and_then(|m| m.director_version())
            .is_some_and(|v| v < 500)
        {
            movies.push((p.display().to_string(), d));
        }
    }
    if let Some(p) = common::require_fixture("projector_d40_16bit.exe") {
        let c = container::open(&p).unwrap();
        for (i, e) in container::movies(&c)
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == EmbeddedKind::Movie)
        {
            movies.push((
                format!("d40_16bit movie {}", i + 1),
                extract(&c.data, e).unwrap(),
            ));
        }
    }
    let mut decoded = 0;
    for (name, d) in &movies {
        let movie = Movie::parse(d).unwrap();
        let members = cast::members(&movie).unwrap_or_else(|e| panic!("{name}: {e}"));
        for m in members
            .iter()
            .filter(|m| m.kind == MemberKind::Bitmap && m.child(b"BITD").is_some())
        {
            let info =
                BitmapInfo::parse_for(m).unwrap_or_else(|e| panic!("{name} #{}: {e}", m.number));
            let img = bitmap::decode(&movie, &members, m)
                .unwrap_or_else(|e| panic!("{name} #{}: {e}", m.number));
            assert_eq!(
                (img.width, img.height),
                (info.width, info.height),
                "{name} #{}",
                m.number
            );
            decoded += 1;
        }
    }
    eprintln!("decoded {decoded} D4 bitmaps from {} movies", movies.len());
    if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
        assert!(
            decoded >= 70,
            "expected the fixture's 73 bitmaps and the corpus ones, got {decoded}"
        );
    }
}

#[test]
fn d4_palette_members_carry_their_colours() {
    let Some(d) = corpus("director-tests/saving/palette_d4_mac.dir") else {
        return;
    };
    let movie = Movie::parse(&d).unwrap();
    let members = cast::members(&movie).unwrap();
    let p = members
        .iter()
        .find(|m| m.kind == MemberKind::Palette)
        .unwrap();
    let clut = movie.chunk(p.child(b"CLUT").unwrap() as usize).unwrap();
    assert_eq!(bitmap::read_clut(clut).len(), 256);
}

#[test]
fn a_truncated_d4_member_header_is_unparsed_not_a_panic() {
    // D4 layout claiming more specific data than the chunk holds
    let body = [0x7f, 0xff, 0, 0, 0, 0, 1, 0];
    assert!(cast::parse_d4_header(&body).is_none());
    assert!(cast::parse_d4_header(&[0, 1]).is_none());
}

#[test]
fn the_stage_size_comes_from_the_config_chunk() {
    if let Some(p) = common::require_sample("Vigilance 1.0.app") {
        let raw = std::fs::read(p).unwrap();
        let movie = extract(&raw, &container::find_embedded(&raw)[0]).unwrap();
        assert_eq!(Movie::parse(&movie).unwrap().stage_size(), Some((800, 600)));
    }
    let mut sized = 0;
    for p in common::corpus_files() {
        let d = std::fs::read(&p).unwrap();
        let Ok(m) = Movie::parse(&d) else { continue };
        if let Some((w, h)) = m.stage_size() {
            assert!(
                (1..=4096).contains(&w) && (1..=4096).contains(&h),
                "{}: {w}x{h}",
                p.display()
            );
            sized += 1;
        }
    }
    eprintln!("stage size read for {sized} corpus movies");
}
