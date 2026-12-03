//! Original media files embedded in members (`ediM` chunks): imported MP3,
//! JPEG, PNG and so on, kept by Director as the user supplied them.

use crate::cast::Member;
use crate::error::Result;
use crate::riff::Movie;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mp3,
    Wav,
    Aiff,
    Jpeg,
    Png,
    Gif,
    Bmp,
    Unknown,
}

impl Kind {
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Mp3 => "mp3",
            Kind::Wav => "wav",
            Kind::Aiff => "aiff",
            Kind::Jpeg => "jpg",
            Kind::Png => "png",
            Kind::Gif => "gif",
            Kind::Bmp => "bmp",
            Kind::Unknown => "bin",
        }
    }
}

/// Identify a file format from its first bytes.
pub fn sniff(b: &[u8]) -> Kind {
    let at = |range: std::ops::Range<usize>| b.get(range);
    match b {
        [b'I', b'D', b'3', ..] => Kind::Mp3,
        [0xff, x, ..] if x & 0xe0 == 0xe0 => Kind::Mp3,
        [0xff, 0xd8, 0xff, ..] => Kind::Jpeg,
        [0x89, b'P', b'N', b'G', ..] => Kind::Png,
        [b'G', b'I', b'F', b'8', ..] => Kind::Gif,
        [b'B', b'M', ..] => Kind::Bmp,
        _ if at(0..4) == Some(b"RIFF") && at(8..12) == Some(b"WAVE") => Kind::Wav,
        _ if at(0..4) == Some(b"FORM") && matches!(at(8..12), Some(b"AIFF" | b"AIFC")) => {
            Kind::Aiff
        }
        _ => Kind::Unknown,
    }
}

/// The original media file kept with a member, if any (non-empty `ediM`).
pub fn original<'a>(movie: &Movie<'a>, member: &Member) -> Result<Option<&'a [u8]>> {
    match member.child(b"ediM") {
        Some(id) => Ok(Some(movie.chunk(id as usize)?).filter(|b| !b.is_empty())),
        None => Ok(None),
    }
}
