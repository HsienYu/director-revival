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

/// Sample rate from an 80-bit IEEE extended float, if it is a whole number
/// of a plausible size (1 Hz to 768 kHz).
fn extended_rate(b: &[u8]) -> Option<u32> {
    let exp = i32::from(u16::from_be_bytes([*b.first()?, *b.get(1)?]) & 0x7FFF);
    let mant = u64::from_be_bytes(b.get(2..10)?.try_into().ok()?);
    if exp == 0x7FFF || mant == 0 || (b[0] & 0x80) != 0 {
        return None;
    }
    let shift = exp - 16383;
    if !(0..=31).contains(&shift) {
        return None;
    }
    let rate = mant >> (63 - shift);
    u32::try_from(rate)
        .ok()
        .filter(|r| (1..=768_000).contains(r))
}

/// A whole AIFF or uncompressed AIFF-C file (`NONE`, `sowt`) as a PCM WAV
/// file: samples become little-endian, 8-bit samples unsigned. Other
/// AIFF-C compressions are refused with their name. Lengths in the file are
/// checked against the data; fewer samples than declared are kept as found.
pub fn aiff_to_wav(data: &[u8]) -> Result<Vec<u8>> {
    let bad = |why: &str| Error::Unsupported(format!("not a usable AIFF file: {why}"));
    if data.len() < 12 || &data[0..4] != b"FORM" {
        return Err(bad("no FORM header"));
    }
    let aifc = match &data[8..12] {
        b"AIFF" => false,
        b"AIFC" => true,
        _ => return Err(bad("not AIFF or AIFF-C")),
    };
    let form_end = (u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize)
        .saturating_add(8)
        .min(data.len());
    let mut comm = None;
    let mut ssnd = None;
    let mut at = 12usize;
    while at + 8 <= form_end {
        let id = &data[at..at + 4];
        let len =
            u32::from_be_bytes([data[at + 4], data[at + 5], data[at + 6], data[at + 7]]) as usize;
        let body_start = at + 8;
        let body_end = body_start
            .checked_add(len)
            .ok_or_else(|| bad("chunk length overflows"))?;
        if body_end > form_end {
            if id == b"SSND" {
                // a truncated sound chunk: keep the samples that are there
                ssnd = Some(&data[body_start..form_end]);
                break;
            }
            return Err(bad("a chunk runs past the end of the file"));
        }
        let body = &data[body_start..body_end];
        match id {
            b"COMM" => comm = Some(body),
            b"SSND" => ssnd = Some(body),
            _ => {}
        }
        at = body_end + (len & 1);
    }
    let comm = comm.ok_or_else(|| bad("no COMM chunk"))?;
    let ssnd = ssnd.ok_or_else(|| bad("no SSND chunk"))?;
    if comm.len() < 18 {
        return Err(bad("COMM chunk too short"));
    }
    let channels = u16::from_be_bytes([comm[0], comm[1]]);
    let frames = u32::from_be_bytes([comm[2], comm[3], comm[4], comm[5]]);
    let bits = u16::from_be_bytes([comm[6], comm[7]]);
    let rate = extended_rate(&comm[8..18]).ok_or_else(|| bad("unusable sample rate"))?;
    let little = if aifc {
        match comm.get(18..22) {
            Some(b"NONE") => false,
            Some(b"sowt") => true,
            Some(other) => {
                return Err(Error::Unsupported(format!(
                    "compressed AIFF-C ({}) is not supported",
                    String::from_utf8_lossy(other)
                )));
            }
            None => return Err(bad("AIFF-C without a compression type")),
        }
    } else {
        false
    };
    if channels == 0 || channels > 32 {
        return Err(bad("channel count"));
    }
    if bits == 0 || bits > 32 {
        return Err(bad("sample size"));
    }
    if ssnd.len() < 8 {
        return Err(bad("SSND chunk too short"));
    }
    let offset = u32::from_be_bytes([ssnd[0], ssnd[1], ssnd[2], ssnd[3]]) as usize;
    let samples = ssnd.get(8usize.saturating_add(offset)..).unwrap_or(&[]);
    let bytes_per = usize::from(bits.div_ceil(8));
    let frame = bytes_per * usize::from(channels);
    let declared = (frames as usize).saturating_mul(frame);
    let take = samples.len().min(declared) / frame * frame;
    if take == 0 {
        return Err(bad("no samples"));
    }
    let mut pcm = Vec::with_capacity(take);
    for s in samples[..take].chunks_exact(bytes_per) {
        match (bytes_per, little) {
            (1, _) => pcm.push(s[0] ^ 0x80),
            (_, true) => pcm.extend_from_slice(s),
            (_, false) => pcm.extend(s.iter().rev()),
        }
    }
    let mut out = wav_header(pcm.len(), rate, channels, (bytes_per * 8) as u16)?;
    out.extend(pcm);
    Ok(out)
}
