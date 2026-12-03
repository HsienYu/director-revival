#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Bitmap member decoding. Ground truth: the source BMPs shipped with
//! tonguetwister's images.dir (Director 6.5, Windows), Director's own 32-bit
//! conversions in predefined_palettes.dir, and Vigilance (Director 8, Mac).

mod common;

use common::bmp;
use revival_core::Error;
use revival_core::bitmap::{self, BitmapInfo, Image, PaletteRef};
use revival_core::cast::{self, Member, MemberKind};
use revival_core::riff::Movie;
use std::path::PathBuf;

fn tt(file: &str) -> Option<PathBuf> {
    let p = common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with(format!("tonguetwister/test/data/{file}")))?;
    Some(p)
}

fn bmp_path(name: &str) -> PathBuf {
    tt("images.dir")
        .unwrap()
        .parent()
        .unwrap()
        .join("images")
        .join(name)
}

fn load(path: &PathBuf) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

fn member<'a>(members: &'a [Member<'a>], number: u32) -> &'a Member<'a> {
    members
        .iter()
        .find(|m| m.library == 0 && m.number == number)
        .unwrap()
}

fn decode(data: &[u8], number: u32) -> Image {
    let movie = Movie::parse(data).unwrap();
    let members = cast::members(&movie).unwrap();
    bitmap::decode(&movie, &members, member(&members, number)).unwrap()
}

fn assert_same_rgb(img: &Image, truth: &bmp::Rgb, what: &str) {
    assert_eq!(
        (img.width as usize, img.height as usize),
        (truth.width, truth.height),
        "{what}: size"
    );
    for (i, px) in truth.pixels.iter().enumerate() {
        let got = &img.rgba[i * 4..i * 4 + 3];
        assert_eq!(
            got,
            px,
            "{what}: pixel {i} ({}, {})",
            i % truth.width,
            i / truth.width
        );
    }
}

// ---------- member table ----------

#[test]
fn tonguetwister_members_have_names_and_kinds() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    let m7 = member(&members, 7);
    assert_eq!(m7.kind, MemberKind::Bitmap);
    assert_eq!(m7.name, "65x85_smile_24bit_colors");
    assert_eq!(member(&members, 2).kind, MemberKind::Palette);
    assert_eq!(member(&members, 34).kind, MemberKind::Picture);
}

#[test]
fn bitmap_info_reads_depth_and_palette() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    let info = |n| BitmapInfo::parse(member(&members, n).specific).unwrap();
    assert_eq!((info(7).width, info(7).height, info(7).bpp), (65, 85, 32));
    assert_eq!(info(3).bpp, 4);
    assert_eq!(
        info(3).palette,
        PaletteRef::Member {
            library: -1,
            member: 2
        }
    );
    assert_eq!(info(4).palette, PaletteRef::Builtin(-102));
    assert_eq!(
        info(1).bpp,
        1,
        "short spec without depth fields means 1-bit"
    );
}

// ---------- pixels against source BMPs ----------

#[test]
fn true_colour_bitmaps_match_their_source_bmp_exactly() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let smile = bmp::read(&bmp_path("65x85_smile_24bit_colors.bmp"));
    assert_same_rgb(&decode(&data, 7), &smile, "member 7 (24-bit import)");
    assert_same_rgb(&decode(&data, 5), &smile, "member 5 (32-bit import)");
    assert_same_rgb(
        &decode(&data, 29),
        &bmp::read(&bmp_path("5x2_pink_small.bmp")),
        "member 29",
    );
    assert_same_rgb(
        &decode(&data, 30),
        &bmp::read(&bmp_path("500x300_pink_large.bmp")),
        "member 30",
    );
}

#[test]
fn four_bit_bitmap_with_imported_palette_matches_source_bmp() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let truth = bmp::read(&bmp_path("65x85_smile_16colors.bmp"));
    assert_same_rgb(&decode(&data, 3), &truth, "member 3");
}

#[test]
fn sixteen_bit_bitmap_matches_source_to_five_bits_per_channel() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let img = decode(&data, 47);
    let truth = bmp::read(&bmp_path("65x85_smile_24bit_colors.bmp"));
    assert_eq!(
        (img.width as usize, img.height as usize),
        (truth.width, truth.height)
    );
    for (i, px) in truth.pixels.iter().enumerate() {
        for c in 0..3 {
            assert_eq!(
                img.rgba[i * 4 + c] >> 3,
                px[c] >> 3,
                "pixel {i} channel {c}"
            );
        }
    }
}

#[test]
fn one_bit_bitmap_is_black_and_white() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let img = decode(&data, 1);
    assert_eq!((img.width, img.height), (65, 79));
    assert!(
        img.rgba
            .chunks(4)
            .all(|p| p[..3] == [0, 0, 0] || p[..3] == [255, 255, 255])
    );
    assert!(img.rgba.chunks(4).any(|p| p[..3] == [0, 0, 0]));
}

// ---------- palettes: Director's own 8-bit -> 32-bit conversions ----------

#[test]
fn system_mac_palette_matches_directors_own_conversion() {
    let Some(p) = tt("predefined_palettes.dir") else {
        return;
    };
    let data = load(&p);
    let eight = decode(&data, 2); // sys_mac_8: pixels 0..255
    let thirty_two = decode(&data, 22); // the same image, converted to 32-bit by Director
    assert_eq!(eight.rgba.len(), thirty_two.rgba.len());
    for i in 0..256 {
        assert_eq!(
            &eight.rgba[i * 4..i * 4 + 3],
            &thirty_two.rgba[i * 4..i * 4 + 3],
            "index {i}"
        );
    }
}

// ---------- Vigilance (Director 8, Mac, custom palette) ----------

#[test]
fn every_vigilance_bitmap_decodes() {
    let Some(path) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let raw = std::fs::read(path).unwrap();
    let e = revival_core::container::find_embedded(&raw)[0];
    let data = revival_core::container::extract(&raw, &e).unwrap();
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    let mut depths = std::collections::BTreeMap::new();
    for m in members.iter().filter(|m| m.kind == MemberKind::Bitmap) {
        let info = BitmapInfo::parse(m.specific).unwrap();
        let img = bitmap::decode(&movie, &members, m)
            .unwrap_or_else(|e| panic!("lib {} #{}: {e}", m.library, m.number));
        assert_eq!((img.width, img.height), (info.width, info.height));
        *depths.entry(info.bpp).or_insert(0) += 1;
    }
    assert_eq!(
        depths.into_iter().collect::<Vec<_>>(),
        vec![(1, 5), (8, 3444), (32, 19)]
    );
}

// ---------- adversarial ----------

fn spec(pitch: u16, w: i16, h: i16, bpp: u8, clut: i16) -> Vec<u8> {
    let mut s = Vec::new();
    s.extend_from_slice(&(pitch | 0x8000).to_be_bytes());
    for v in [0i16, 0, h, w] {
        s.extend_from_slice(&v.to_be_bytes());
    }
    s.extend_from_slice(&[0; 8]);
    s.extend_from_slice(&[0, 0, 0, 0, 0, bpp]);
    s.extend_from_slice(&(-1i16).to_be_bytes());
    s.extend_from_slice(&clut.to_be_bytes());
    s
}

#[test]
fn absurd_dimensions_are_rejected_before_allocating() {
    let info = BitmapInfo::parse(&spec(0x7fff, 32_000, 32_000, 32, 0)).unwrap();
    let r = bitmap::decode_raw(&info, &[0; 16], &bitmap::mac_system_palette());
    assert!(
        matches!(r, Err(Error::Unsupported(_) | Error::Malformed(_))),
        "{r:?}"
    );
}

#[test]
fn unsupported_depth_is_an_error() {
    let info = BitmapInfo::parse(&spec(4, 4, 4, 3, 0)).unwrap();
    assert!(matches!(
        bitmap::decode_raw(&info, &[0; 16], &bitmap::mac_system_palette()),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn pitch_too_small_for_width_is_malformed() {
    let info = BitmapInfo::parse(&spec(2, 10, 1, 8, 0)).unwrap();
    assert!(matches!(
        bitmap::decode_raw(&info, &[0; 10], &bitmap::mac_system_palette()),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn short_or_overlong_rle_data_does_not_panic() {
    let info = BitmapInfo::parse(&spec(4, 4, 4, 8, 0)).unwrap();
    // run claiming 128 copies, then truncated literal
    for bitd in [
        &[0x81u8, 7][..],
        &[0x05, 1, 2][..],
        &[][..],
        &[0x80; 1000][..],
    ] {
        let r = bitmap::decode_raw(&info, bitd, &bitmap::mac_system_palette());
        if let Ok(img) = r {
            assert_eq!(img.rgba.len(), 4 * 4 * 4);
        }
    }
}

#[test]
fn spec_too_short_is_an_error() {
    assert!(BitmapInfo::parse(&[0x80, 0x04, 0, 0]).is_err());
}

#[test]
fn uncompressed_sixteen_bit_matches_its_true_colour_original() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let truth = decode(&data, 35); // 4x4_chess_24bit (uncompressed 32-bit)
    let sixteen = decode(&data, 36); // copy of 35 transformed to 16 bits, uncompressed
    assert_eq!((sixteen.width, sixteen.height), (4, 4));
    for i in 0..16 {
        for c in 0..3 {
            let (got, want) = (sixteen.rgba[i * 4 + c], truth.rgba[i * 4 + c]);
            assert_eq!(
                got >> 3,
                want >> 3,
                "pixel {i} channel {c}: {got} vs {want}"
            );
        }
    }
}

#[test]
fn every_corpus_bitmap_decodes_or_is_a_known_unsupported_case() {
    let mut ok = 0;
    let mut unsupported = std::collections::BTreeMap::<String, usize>::new();
    let mut malformed = Vec::new();
    for p in common::corpus_files() {
        let data = load(&p);
        let Ok(movie) = Movie::parse(&data) else {
            continue;
        }; // compressed Shockwave
        let members = cast::members(&movie).unwrap();
        for m in members.iter().filter(|m| m.kind == MemberKind::Bitmap) {
            match bitmap::decode(&movie, &members, m) {
                Ok(_) => ok += 1,
                Err(Error::Unsupported(why)) => {
                    let reason = why.split(':').next().unwrap_or("").to_owned();
                    let reason = if why.contains("no pixel data") {
                        "linked external file".to_owned()
                    } else {
                        reason
                    };
                    *unsupported.entry(reason).or_default() += 1;
                }
                Err(e) => malformed.push(format!("{} #{}: {e}", p.display(), m.number)),
            }
        }
    }
    eprintln!("decoded {ok}; unsupported {unsupported:?}");
    assert!(
        malformed.is_empty(),
        "{} unexpected errors:\n{}",
        malformed.len(),
        malformed.join("\n")
    );
}

#[test]
fn linked_bitmaps_record_their_original_path() {
    let Some(p) = tt("images.dir") else { return };
    let data = load(&p);
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    assert_eq!(
        member(&members, 9).linked_file.as_deref(),
        Some("C:\\My Documents\\65x85_smile_2colors.bmp")
    );
    assert_eq!(
        member(&members, 7).linked_file,
        None,
        "imported, not linked"
    );
}
