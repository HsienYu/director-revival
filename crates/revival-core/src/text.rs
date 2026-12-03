//! Text: field members (STXT) and legacy encodings.
//!
//! Director stores text in the authoring system's legacy encoding with
//! carriage-return line breaks. The default is inferred from the byte order
//! of the movie (Mac Roman for big-endian, Windows-1252 for little-endian
//! files); works made on Chinese or Japanese systems need an explicit
//! encoding such as `big5` or `shift_jis`.

use crate::cast::Member;
use crate::container::Endian;
use crate::error::{Error, Result, slice};
use crate::riff::Movie;

pub use encoding_rs::Encoding;

/// Look up an encoding by its WHATWG label (`big5`, `shift_jis`, `macintosh`, `windows-1252`, ...).
pub fn encoding_for_label(label: &str) -> Option<&'static Encoding> {
    Encoding::for_label(label.trim().as_bytes())
}

pub fn default_encoding(endian: Endian) -> &'static Encoding {
    match endian {
        Endian::Big => encoding_rs::MACINTOSH,
        Endian::Little => encoding_rs::WINDOWS_1252,
    }
}

/// Decode legacy text and normalise CR / CRLF line breaks to LF.
pub fn decode(bytes: &[u8], encoding: &'static Encoding) -> String {
    let s = encoding.decode_without_bom_handling(bytes).0;
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Unicode format characters (general category Cf, Unicode 15.1): invisible
/// characters that change how surrounding text is shown (bidi overrides,
/// zero-width spaces, tag characters, ...).
const FORMAT_RANGES: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
];

/// Characters that must not reach a terminal or a file name from untrusted
/// input: controls, format characters (Cf) and the line/paragraph separators.
pub fn is_invisible(c: char) -> bool {
    let u = c as u32;
    c.is_control()
        || matches!(c, '\u{2028}' | '\u{2029}')
        || FORMAT_RANGES.iter().any(|&(lo, hi)| (lo..=hi).contains(&u))
}

/// Make untrusted text safe to print on a terminal: [`is_invisible`]
/// characters (including ESC sequences and bidi overrides) become spaces,
/// and the result is cut to `max_chars` characters.
pub fn for_terminal(s: &str, max_chars: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if is_invisible(c) { ' ' } else { c })
        .take(max_chars)
        .collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

/// Text produced by another tool (ProjectorRays' Lingo): kept as is when it
/// is already valid UTF-8 (ASCII always is), otherwise decoded from the
/// movie's legacy encoding. Line breaks are left untouched.
pub fn ensure_utf8(bytes: &[u8], encoding: &'static Encoding) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

/// The text of an STXT chunk body: u32 header length, u32 text length,
/// u32 style length (big-endian), then the text.
pub fn stxt_text(body: &[u8], encoding: &'static Encoding) -> Result<String> {
    let head = slice(body, 0, 8, "STXT header")?;
    let header_len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let text_len = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
    Ok(decode(
        slice(body, header_len, text_len, "STXT text")?,
        encoding,
    ))
}

/// The text of a field member (or any member owning an STXT chunk).
pub fn field_text(
    movie: &Movie,
    member: &Member,
    encoding: Option<&'static Encoding>,
) -> Result<String> {
    let id = member
        .child(b"STXT")
        .ok_or_else(|| Error::Unsupported(format!("member {} has no STXT text", member.number)))?;
    stxt_text(
        movie.chunk(id as usize)?,
        encoding.unwrap_or_else(|| default_encoding(movie.endian)),
    )
}
