#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Built-in palettes. Ground truth: tonguetwister's predefined_palettes.dir,
//! where each 8/4/2-bit member holds the indices 0..n in order and a second
//! member holds Director's own conversion of it to 32 bits.

mod common;

use revival_core::bitmap::{self, mac_system_palette};
use revival_core::cast::{self, Member};
use revival_core::palette::{self, BUILTIN};
use revival_core::riff::Movie;

/// (indexed member, Director's 32-bit conversion, palette id, depth)
const PAIRS: &[(u32, u32, i16, u8)] = &[
    (1, 21, -102, 8),
    (2, 22, -1, 8),
    (3, 23, -2, 8),
    (4, 24, -3, 8),
    (5, 25, -4, 8),
    (6, 26, -5, 8),
    (7, 27, -6, 8),
    (8, 28, -7, 8),
    (9, 29, -101, 8),
    (10, 30, -102, 4),
    (11, 31, -1, 4),
    (12, 32, -2, 4),
    (13, 33, -3, 4),
    (14, 34, -4, 4),
    (15, 35, -5, 4),
    (16, 36, -6, 4),
    (17, 37, -8, 4),
    (18, 38, -101, 4),
    (19, 39, -102, 2),
    (20, 40, -1, 2),
];

fn predefined() -> Option<Vec<u8>> {
    let p = common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with("tonguetwister/test/data/predefined_palettes.dir"))?;
    Some(std::fs::read(p).unwrap())
}

fn find<'a>(ms: &'a [Member<'a>], n: u32) -> &'a Member<'a> {
    ms.iter().find(|m| m.number == n).unwrap()
}

#[test]
fn every_builtin_palette_matches_directors_own_conversion() {
    let Some(data) = predefined() else { return };
    let movie = Movie::parse(&data).unwrap();
    let ms = cast::members(&movie).unwrap();
    for &(indexed, converted, id, depth) in PAIRS {
        let info = bitmap::BitmapInfo::parse(find(&ms, indexed).specific).unwrap();
        assert_eq!(
            (info.palette, info.bpp),
            (bitmap::PaletteRef::Builtin(id), depth),
            "member {indexed}"
        );
        let a = bitmap::decode(&movie, &ms, find(&ms, indexed))
            .unwrap_or_else(|e| panic!("member {indexed}: {e}"));
        let b = bitmap::decode(&movie, &ms, find(&ms, converted)).unwrap();
        assert_eq!(
            a.rgba, b.rgba,
            "member {indexed} (palette {id}, {depth}-bit) vs Director's conversion {converted}"
        );
    }
}

#[test]
fn derived_system_mac_table_equals_the_formula() {
    assert_eq!(palette::builtin(-1, 8).unwrap(), &mac_system_palette()[..]);
}

#[test]
fn every_listed_palette_has_the_right_number_of_colours() {
    for &(id, depth, colours) in BUILTIN {
        assert_eq!(colours.len(), 1 << depth, "palette {id} at {depth} bits");
    }
    assert_eq!(BUILTIN.len(), 20);
}

#[test]
fn unknown_palette_ids_are_none() {
    assert!(palette::builtin(-50, 8).is_none());
    assert!(palette::builtin(5, 8).is_none());
    assert!(palette::builtin(-1, 16).is_none());
}
