//! Sound members stored as `sndH` (format header) plus `sndS` (samples).
//!
//! Header fields (big-endian u32): frame count at 0x24, sample rate at 0x2c,
//! bits per sample at 0x44, channels at 0x4c. This layout and the
//! big-endian 16-bit samples are verified on the Director 8 Mac sample
//! (Vigilance) only, so other variants are refused rather than guessed:
//! 8-bit samples and little-endian (Windows) movies give `Unsupported`.

use crate::cast::Member;
use crate::container::Endian;
use crate::error::{Error, Result, slice};
use crate::riff::Movie;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub frames: u32,
    pub rate: u32,
    pub bits: u16,
    pub channels: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    /// Interleaved little-endian samples, as WAV expects.
    pub samples_le: Vec<u8>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples_le.len() / (usize::from(self.channels) * usize::from(self.bits) / 8)
    }
}

pub fn parse_snd_h(h: &[u8]) -> Result<Format> {
    slice(h, 0, 0x50, "sndH header")?;
    let word = |at: usize| u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]);
    let (frames, rate, bits, channels) = (word(0x24), word(0x2c), word(0x44), word(0x4c));
    if bits != 16 {
        return Err(Error::Unsupported(format!(
            "{bits}-bit sndH samples (only 16-bit is verified)"
        )));
    }
    if !(1..=2).contains(&channels) || !(1..=192_000).contains(&rate) {
        return Err(Error::Unsupported(format!(
            "sound with {channels} channels at {rate} Hz"
        )));
    }
    Ok(Format {
        frames,
        rate,
        bits: bits as u16,
        channels: channels as u16,
    })
}

pub fn pcm_from(fmt: &Format, samples: &[u8]) -> Result<Pcm> {
    let need = (fmt.frames as usize)
        .checked_mul(usize::from(fmt.channels) * usize::from(fmt.bits) / 8)
        .ok_or_else(|| Error::Malformed("sound size overflows".into()))?;
    let data = samples.get(..need).ok_or_else(|| {
        Error::Malformed(format!(
            "sound data is {} bytes, header needs {need}",
            samples.len()
        ))
    })?;
    let mut le = Vec::with_capacity(need);
    for pair in data.as_chunks::<2>().0 {
        le.extend_from_slice(&[pair[1], pair[0]]);
    }
    Ok(Pcm {
        rate: fmt.rate,
        channels: fmt.channels,
        bits: fmt.bits,
        samples_le: le,
    })
}

/// Decode a sound member that uses sndH/sndS.
pub fn decode(movie: &Movie, member: &Member) -> Result<Pcm> {
    let (Some(h), Some(s)) = (member.child(b"sndH"), member.child(b"sndS")) else {
        return Err(Error::Unsupported(format!(
            "sound member {} has no sndH/sndS data",
            member.number
        )));
    };
    if movie.endian != Endian::Big {
        return Err(Error::Unsupported(
            "sndH/sndS in little-endian movies is not verified yet".into(),
        ));
    }
    pcm_from(
        &parse_snd_h(movie.chunk(h as usize)?)?,
        movie.chunk(s as usize)?,
    )
}

/// The 44-byte header of a PCM WAV file holding `data_len` bytes of samples.
/// Fails when the sizes do not fit the format's 32-bit fields.
pub fn wav_header(data_len: usize, rate: u32, channels: u16, bits: u16) -> Result<Vec<u8>> {
    let too_big = || {
        Error::Unsupported(format!(
            "sound of {data_len} bytes is too large for a WAV file"
        ))
    };
    let data_len = u32::try_from(data_len).map_err(|_| too_big())?;
    let riff_len = data_len.checked_add(36).ok_or_else(too_big)?;
    let block = channels
        .checked_mul(bits / 8)
        .ok_or_else(|| Error::Unsupported("WAV block size overflows".into()))?;
    let byte_rate = rate
        .checked_mul(u32::from(block))
        .ok_or_else(|| Error::Unsupported("WAV byte rate overflows".into()))?;
    let mut w = Vec::with_capacity(44);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&riff_len.to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&channels.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&byte_rate.to_le_bytes());
    w.extend_from_slice(&block.to_le_bytes());
    w.extend_from_slice(&bits.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    Ok(w)
}

/// A canonical PCM WAV file.
pub fn to_wav(pcm: &Pcm) -> Result<Vec<u8>> {
    let mut w = wav_header(pcm.samples_le.len(), pcm.rate, pcm.channels, pcm.bits)?;
    w.extend_from_slice(&pcm.samples_le);
    Ok(w)
}
