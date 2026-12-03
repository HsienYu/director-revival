#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Cast library names, text fields, sounds and embedded original media.

mod common;

use revival_core::cast::{self, MemberKind};
use revival_core::container::{extract, find_embedded};
use revival_core::riff::Movie;
use revival_core::{Error, media, sound, text};

fn vigilance() -> Option<Vec<u8>> {
    let raw = std::fs::read(common::require_sample("Vigilance 1.0.app")?).unwrap();
    let e = find_embedded(&raw)[0];
    Some(extract(&raw, &e).unwrap())
}

fn corpus(file: &str) -> Option<Vec<u8>> {
    let p = common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with(file))?;
    Some(std::fs::read(p).unwrap())
}

// ---------- cast library names ----------

#[test]
fn vigilance_library_names() {
    let Some(data) = vigilance() else { return };
    let movie = Movie::parse(&data).unwrap();
    // castLib order as stored in the file's MCsL (checked with an independent dump)
    assert_eq!(
        cast::library_names(&movie).unwrap(),
        [
            "Internal",
            "homme",
            "femme",
            "caddie",
            "garcon",
            "fille",
            "voiture",
            "decors",
            "materiaux"
        ]
    );
}

#[test]
fn movie_without_cast_list_has_one_internal_library() {
    let Some(data) = corpus("director-tests/saving/text_d4_mac.dir") else {
        return;
    };
    let movie = Movie::parse(&data).unwrap();
    assert_eq!(cast::library_names(&movie).unwrap(), ["Internal"]);
}

// ---------- text ----------

#[test]
fn vigilance_field_text_is_decoded_from_mac_roman() {
    let Some(data) = vigilance() else { return };
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    let m = members
        .iter()
        .find(|m| m.library == 0 && m.number == 1)
        .unwrap();
    assert_eq!(m.kind, MemberKind::Field);
    let t = text::field_text(&movie, m, None).unwrap();
    assert!(t.starts_with("A FAIRE\n"), "{t:?}");
    assert!(t.contains("murs à pipi"), "accented Mac Roman text: {t:?}");
    assert!(!t.contains('\r'));
}

#[test]
fn every_corpus_field_decodes() {
    let mut n = 0;
    for p in common::corpus_files() {
        let data = std::fs::read(&p).unwrap();
        let Ok(movie) = Movie::parse(&data) else {
            continue;
        };
        let Ok(members) = cast::members(&movie) else {
            continue;
        };
        for m in members.iter().filter(|m| m.child(b"STXT").is_some()) {
            text::field_text(&movie, m, None)
                .unwrap_or_else(|e| panic!("{} #{}: {e}", p.display(), m.number));
            n += 1;
        }
    }
    eprintln!("decoded {n} corpus text chunks");
}

#[test]
fn explicit_encoding_overrides_the_platform_default() {
    // "中文" in Big5 inside an STXT body
    let body = text::stxt_text(&stxt(&[0xa4, 0xa4, 0xa4, 0xe5]), encoding_for("big5")).unwrap();
    assert_eq!(body, "中文");
    assert_eq!(
        text::stxt_text(&stxt(b"caf\x8e"), encoding_for("macintosh")).unwrap(),
        "café"
    );
    assert_eq!(
        text::stxt_text(&stxt(b"caf\xe9"), encoding_for("windows-1252")).unwrap(),
        "café"
    );
}

fn encoding_for(label: &str) -> &'static text::Encoding {
    text::encoding_for_label(label).unwrap()
}

fn stxt(body: &[u8]) -> Vec<u8> {
    let mut s = Vec::new();
    for v in [12u32, body.len() as u32, 0] {
        s.extend_from_slice(&v.to_be_bytes());
    }
    s.extend_from_slice(body);
    s
}

#[test]
fn stxt_claiming_more_text_than_present_is_malformed() {
    let mut s = stxt(b"abc");
    s[4..8].copy_from_slice(&1000u32.to_be_bytes());
    assert!(matches!(
        text::stxt_text(&s, encoding_for("macintosh")),
        Err(Error::Truncated { .. } | Error::Malformed(_))
    ));
    assert!(text::stxt_text(&[0, 0], encoding_for("macintosh")).is_err());
}

#[test]
fn unknown_encoding_label_is_none() {
    assert!(text::encoding_for_label("klingon-8").is_none());
}

// ---------- sound ----------

#[test]
fn vigilance_sounds_are_16_bit_mono_44k() {
    let Some(data) = vigilance() else { return };
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    let m = members
        .iter()
        .find(|m| m.library == 0 && m.number == 61)
        .unwrap();
    assert_eq!(m.kind, MemberKind::Sound);
    let pcm = sound::decode(&movie, m).unwrap();
    assert_eq!((pcm.rate, pcm.channels, pcm.bits), (44_100, 1, 16));
    assert_eq!(pcm.frames(), 24_219);
    assert_eq!(
        &pcm.samples_le[..4],
        &[0x76, 0x00, 0x47, 0x00],
        "big-endian samples converted to little-endian"
    );
    let wav = sound::to_wav(&pcm).unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(&wav[8..16], b"WAVEfmt ");
    assert_eq!(wav.len(), 44 + 48_438);
}

#[test]
fn truncated_sound_header_is_an_error() {
    assert!(sound::parse_snd_h(&[0; 20]).is_err());
}

#[test]
fn sound_data_shorter_than_its_header_claims_is_malformed() {
    let mut h = vec![0u8; 100];
    h[0x24..0x28].copy_from_slice(&1000u32.to_be_bytes()); // frames
    h[0x2c..0x30].copy_from_slice(&44_100u32.to_be_bytes());
    h[0x44..0x48].copy_from_slice(&16u32.to_be_bytes());
    h[0x4c..0x50].copy_from_slice(&1u32.to_be_bytes());
    let fmt = sound::parse_snd_h(&h).unwrap();
    assert!(matches!(
        sound::pcm_from(&fmt, &[0; 10]),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn absurd_sound_format_is_unsupported() {
    let mut h = vec![0u8; 100];
    h[0x2c..0x30].copy_from_slice(&44_100u32.to_be_bytes());
    h[0x44..0x48].copy_from_slice(&13u32.to_be_bytes());
    h[0x4c..0x50].copy_from_slice(&1u32.to_be_bytes());
    assert!(matches!(sound::parse_snd_h(&h), Err(Error::Unsupported(_))));
}

// ---------- embedded original media (ediM) ----------

#[test]
fn blingo_sounds_are_embedded_mp3_files() {
    let Some(data) = corpus("Texts_Fields/MemberTypes/DirFileWith_3_Sounds.dir") else {
        return;
    };
    let movie = Movie::parse(&data).unwrap();
    let members = cast::members(&movie).unwrap();
    let sounds: Vec<_> = members
        .iter()
        .filter(|m| m.kind == MemberKind::Sound)
        .collect();
    assert_eq!(sounds.len(), 3);
    for m in sounds {
        let bytes = media::original(&movie, m).unwrap().unwrap();
        assert_eq!(media::sniff(bytes), media::Kind::Mp3, "member {}", m.number);
    }
}

#[test]
fn sniffing_recognises_common_formats_and_falls_back() {
    use media::Kind::*;
    assert_eq!(media::sniff(b"ID3\x04rest"), Mp3);
    assert_eq!(media::sniff(&[0xff, 0xfb, 0x90, 0x00]), Mp3);
    assert_eq!(media::sniff(b"RIFF\0\0\0\0WAVEfmt "), Wav);
    assert_eq!(media::sniff(b"FORM\0\0\0\0AIFF"), Aiff);
    assert_eq!(media::sniff(&[0xff, 0xd8, 0xff, 0xe0]), Jpeg);
    assert_eq!(media::sniff(b"\x89PNG\r\n\x1a\n"), Png);
    assert_eq!(media::sniff(b"GIF89a"), Gif);
    assert_eq!(media::sniff(b"BM\0\0"), Bmp);
    assert_eq!(media::sniff(b""), Unknown);
    assert_eq!(
        media::sniff(b"RIFF"),
        Unknown,
        "truncated RIFF is not a WAV"
    );
    assert_eq!(Unknown.extension(), "bin");
}

#[test]
fn wav_header_rejects_sizes_a_wav_cannot_describe() {
    assert!(sound::wav_header(48_438, 44_100, 1, 16).is_ok());
    assert!(
        sound::wav_header(u32::MAX as usize - 35, 44_100, 1, 16).is_err(),
        "36 + len overflows u32"
    );
    assert!(sound::wav_header(usize::MAX, 44_100, 1, 16).is_err());
}

#[test]
fn ensure_utf8_keeps_utf8_and_transcodes_legacy_bytes() {
    let mac = encoding_for("macintosh");
    assert_eq!(
        text::ensure_utf8(b"on x\n  -- caf\xc3\xa9\n", mac),
        "on x\n  -- café\n",
        "valid UTF-8 is kept"
    );
    assert_eq!(
        text::ensure_utf8(b"\"Don\xd5t Panic!\"", mac),
        "\"Don\u{2019}t Panic!\"",
        "Mac Roman quote"
    );
    assert_eq!(
        text::ensure_utf8(b"a\rb", mac),
        "a\rb",
        "line breaks untouched"
    );
}

#[test]
fn terminal_text_drops_every_invisible_format_character() {
    let s = text::for_terminal("x\u{200b}\u{feff}\u{2066}\u{e0041}\u{061c}\u{2029}y", 100);
    assert!(s.starts_with('x') && s.trim_end().ends_with('y'));
    assert!(
        !s.chars().any(|c| matches!(
            c,
            '\u{200b}' | '\u{feff}' | '\u{2066}' | '\u{e0041}' | '\u{061c}' | '\u{2029}'
        )),
        "{s:?}"
    );
}
