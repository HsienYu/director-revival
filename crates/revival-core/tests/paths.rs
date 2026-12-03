#![allow(clippy::unwrap_used)]

//! Output file naming from untrusted input names.

use revival_core::container::EmbeddedKind;
use revival_core::paths::safe_file_stem;

#[test]
fn ordinary_names_are_kept() {
    assert_eq!(safe_file_stem("Vigilance 1.0"), "Vigilance 1.0");
    assert_eq!(safe_file_stem("projector_d40_16bit"), "projector_d40_16bit");
    assert_eq!(safe_file_stem("監視遊戲"), "監視遊戲", "CJK is kept");
}

#[test]
fn separators_and_traversal_cannot_escape() {
    for hostile in [
        "../../etc/passwd",
        "/abs/path",
        "a/b",
        "a\\b",
        "..",
        ".",
        "....",
    ] {
        let s = safe_file_stem(hostile);
        assert!(
            !s.contains('/') && !s.contains('\\'),
            "{hostile:?} -> {s:?}"
        );
        assert!(
            !s.starts_with('.'),
            "{hostile:?} -> {s:?} must not be hidden or relative"
        );
        assert!(!s.is_empty(), "{hostile:?}");
    }
}

#[test]
fn control_characters_are_replaced() {
    let s = safe_file_stem("a\0b\nc\x7f\u{202e}d");
    assert!(
        s.chars().all(|c| !c.is_control() && c != '\u{202e}'),
        "{s:?}"
    );
}

#[test]
fn empty_or_unusable_names_get_a_default() {
    assert_eq!(safe_file_stem(""), "movie");
    assert_eq!(safe_file_stem("///"), "movie");
}

#[test]
fn very_long_names_are_bounded() {
    let s = safe_file_stem(&"x".repeat(10_000));
    assert!(s.len() <= 100, "{}", s.len());
    let s = safe_file_stem(&"監".repeat(1_000));
    assert!(
        s.len() <= 100 && s.chars().all(|c| c == '監'),
        "cut on a char boundary"
    );
}

#[test]
fn extensions_follow_the_embedded_kind() {
    assert_eq!(EmbeddedKind::Movie.extension(), "dxr");
    assert_eq!(EmbeddedKind::Cast.extension(), "cxt");
    assert_eq!(EmbeddedKind::ShockwaveMovie.extension(), "dcr");
    assert_eq!(EmbeddedKind::ShockwaveCast.extension(), "cct");
}

#[test]
fn windows_reserved_characters_are_replaced() {
    let s = safe_file_stem("a<b>c:d\"e|f?g*h");
    assert!(!s.contains(['<', '>', ':', '"', '|', '?', '*']), "{s:?}");
}

#[test]
fn windows_reserved_device_names_are_altered() {
    for name in ["CON", "nul", "Com1", "LPT9", "aux.txt"] {
        let s = safe_file_stem(name);
        let base = s.split('.').next().unwrap().to_ascii_uppercase();
        assert!(
            !["CON", "NUL", "COM1", "LPT9", "AUX"].contains(&base.as_str()),
            "{name:?} -> {s:?}"
        );
    }
    assert_eq!(
        safe_file_stem("console"),
        "console",
        "only exact device names change"
    );
}

#[test]
fn invisible_format_characters_are_replaced() {
    let s = safe_file_stem("a\u{200b}b\u{feff}c\u{2066}d\u{e0041}e\u{00ad}f\u{2028}g");
    for bad in [
        '\u{200b}',
        '\u{feff}',
        '\u{2066}',
        '\u{e0041}',
        '\u{00ad}',
        '\u{2028}',
    ] {
        assert!(!s.contains(bad), "{s:?} contains U+{:04X}", bad as u32);
    }
}
