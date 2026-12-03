//! Bitmap members: header ("specific data") parsing and BITD decoding.
//!
//! BITD holds `pitch * height` bytes, PackBits-compressed when shorter.
//! Rows are packed MSB-first for 1/2/4-bit; 8-bit rows are palette indices;
//! 16-bit pixels are RGB555. Compressed (PackBits) rows are planar: 16-bit
//! rows hold all high bytes then all low bytes, and 32-bit rows hold the A,
//! R, G and B planes one after another. Uncompressed data is interleaved:
//! big-endian 16-bit values, or ARGB per pixel (verified on tonguetwister
//! members 29, 35 and 36 against their sources). Director
//! before 8.5 ignores the alpha plane, so output alpha is opaque.

use crate::cast::{Member, MemberKind};
use crate::error::{Error, Result};
use crate::riff::Movie;

/// Larger images are refused before allocating (64 Mpixel, 256 MiB RGBA).
pub const MAX_PIXELS: u64 = 1 << 26;

pub type Palette = [[u8; 3]];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteRef {
    /// Built-in palette id (-1 System Mac, -2 Rainbow, ..., -102 System Win).
    Builtin(i16),
    /// Palette member `member` in cast library `library` (<= 0: unspecified).
    Member { library: i16, member: i16 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitmapInfo {
    pub width: u32,
    pub height: u32,
    pub pitch: usize,
    pub bpp: u8,
    pub reg_x: i16,
    pub reg_y: i16,
    pub palette: PaletteRef,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA, 4 bytes per pixel.
    pub rgba: Vec<u8>,
}

fn be16(s: &[u8], at: usize) -> i16 {
    i16::from_be_bytes([s[at], s[at + 1]])
}

impl BitmapInfo {
    /// Parse a member's bitmap header in the CASt layout it was read with.
    pub fn parse_for(m: &Member) -> Result<Self> {
        match m.layout {
            crate::cast::Layout::D4 => Self::parse_layout(m.specific, 24),
            crate::cast::Layout::D5 => Self::parse_layout(m.specific, 26),
        }
    }

    /// Parse a Director 5+ bitmap header.
    pub fn parse(spec: &[u8]) -> Result<Self> {
        Self::parse_layout(spec, 26)
    }

    /// `clut_at` is where the palette id sits: 26 in D5+ (after a cast library
    /// field at 24), 24 in D4, which has no cast library field.
    fn parse_layout(spec: &[u8], clut_at: usize) -> Result<Self> {
        if spec.len() < 22 {
            return Err(Error::Malformed(format!(
                "bitmap header is {} bytes, expected at least 22",
                spec.len()
            )));
        }
        let raw_pitch = u16::from_be_bytes([spec[0], spec[1]]);
        let (top, left, bottom, right) =
            (be16(spec, 2), be16(spec, 4), be16(spec, 6), be16(spec, 8));
        let width = i32::from(right) - i32::from(left);
        let height = i32::from(bottom) - i32::from(top);
        if width < 0 || height < 0 {
            return Err(Error::Malformed(format!(
                "bitmap rectangle has negative size {width}x{height}"
            )));
        }
        let has_depth = raw_pitch & 0x8000 != 0 && spec.len() >= 24;
        let bpp = if has_depth { spec[23] } else { 1 };
        let palette = if has_depth && spec.len() >= clut_at + 2 {
            let lib = if clut_at >= 26 { be16(spec, 24) } else { -1 };
            let clut = be16(spec, clut_at);
            if clut <= 0 {
                PaletteRef::Builtin(clut.saturating_sub(1))
            } else {
                PaletteRef::Member {
                    library: lib,
                    member: clut,
                }
            }
        } else {
            PaletteRef::Builtin(-1)
        };
        Ok(BitmapInfo {
            width: width as u32,
            height: height as u32,
            pitch: usize::from(raw_pitch & 0x3fff),
            bpp,
            reg_x: be16(spec, 20),
            reg_y: be16(spec, 18),
            palette,
        })
    }
}

/// PackBits: n < 0x80 copies n+1 literal bytes, otherwise repeats the next byte 257-n times.
fn unpack_bits(data: &[u8], expected: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected);
    let mut i = 0;
    while i < data.len() && out.len() < expected {
        let n = data[i] as usize;
        i += 1;
        if n < 0x80 {
            let end = (i + n + 1).min(data.len());
            out.extend_from_slice(&data[i..end]);
            i = end;
        } else if let Some(&b) = data.get(i) {
            out.resize(out.len() + 257 - n, b);
            i += 1;
        }
    }
    out.truncate(expected);
    out
}

/// The Macintosh system palette: a 6x6x6 colour cube, then red, green, blue
/// and grey ramps, then black. Index 0 is white.
pub fn mac_system_palette() -> Vec<[u8; 3]> {
    let mut pal = Vec::with_capacity(256);
    for i in 0..215u32 {
        let c = |q: u32| (0xff - q * 0x33) as u8;
        pal.push([c(i / 36), c((i / 6) % 6), c(i % 6)]);
    }
    let ramp = [0xee, 0xdd, 0xbb, 0xaa, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    for ch in 0..4 {
        for &v in &ramp {
            pal.push(match ch {
                0 => [v, 0, 0],
                1 => [0, v, 0],
                2 => [0, 0, v],
                _ => [v, v, v],
            });
        }
    }
    pal.push([0, 0, 0]);
    pal
}

/// Decode pixel data with an already-resolved palette (used for depths <= 8).
pub fn decode_raw(info: &BitmapInfo, bitd: &[u8], palette: &Palette) -> Result<Image> {
    let (w, h) = (info.width as usize, info.height as usize);
    if (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(Error::Unsupported(format!(
            "bitmap {w}x{h} exceeds {MAX_PIXELS} pixels"
        )));
    }
    let bpp = info.bpp as usize;
    if ![1, 2, 4, 8, 16, 32].contains(&bpp) {
        return Err(Error::Unsupported(format!("bitmap depth {bpp}")));
    }
    let min_pitch = (w * bpp).div_ceil(8);
    if info.pitch < min_pitch {
        return Err(Error::Malformed(format!(
            "pitch {} too small for {w} pixels at {bpp} bits",
            info.pitch
        )));
    }
    let need = info.pitch * h;
    let compressed = bitd.len() < need;
    let px = if compressed {
        unpack_bits(bitd, need)
    } else {
        bitd[..need].to_vec()
    };
    if px.len() < need {
        return Err(Error::Malformed(format!(
            "bitmap data decodes to {} bytes, {need} expected",
            px.len()
        )));
    }
    let colour = |i: usize| palette.get(i).copied().unwrap_or([0, 0, 0]);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &px[y * info.pitch..(y + 1) * info.pitch];
        for x in 0..w {
            let rgb = match bpp {
                // compressed rows are planar (A..., R..., G..., B...);
                // uncompressed pixels are interleaved ARGB
                32 if compressed => [row[w + x], row[2 * w + x], row[3 * w + x]],
                32 => [row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]],
                16 => {
                    // compressed rows: high bytes then low bytes; uncompressed: big-endian pairs
                    let v = if compressed {
                        u16::from_be_bytes([row[x], row[w + x]])
                    } else {
                        u16::from_be_bytes([row[2 * x], row[2 * x + 1]])
                    };
                    let c = |s: u16| {
                        let q = ((v >> s) & 0x1f) as u8;
                        (q << 3) | (q >> 2)
                    };
                    [c(10), c(5), c(0)]
                }
                8 => colour(row[x] as usize),
                1 => {
                    if (row[x / 8] >> (7 - x % 8)) & 1 == 1 {
                        [0, 0, 0]
                    } else {
                        [255, 255, 255]
                    }
                }
                _ => {
                    let per = 8 / bpp;
                    let shift = 8 - bpp * (x % per + 1);
                    colour(((row[x / per] >> shift) & ((1 << bpp) - 1)) as usize)
                }
            };
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    Ok(Image {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Read a CLUT chunk: 6 bytes per colour (16-bit R, G, B; high byte used).
pub fn read_clut(data: &[u8]) -> Vec<[u8; 3]> {
    data.as_chunks::<6>()
        .0
        .iter()
        .map(|c| [c[0], c[2], c[4]])
        .collect()
}

fn resolve_palette(
    movie: &Movie,
    members: &[Member],
    m: &Member,
    info: &BitmapInfo,
) -> Result<Vec<[u8; 3]>> {
    if info.bpp > 8 || info.bpp == 1 {
        return Ok(Vec::new());
    }
    match info.palette {
        PaletteRef::Builtin(id) => crate::palette::builtin(id, info.bpp)
            .map(<[[u8; 3]]>::to_vec)
            .ok_or_else(|| {
                Error::Unsupported(format!("built-in palette {id} at {} bits", info.bpp))
            }),
        PaletteRef::Member { library, member } => {
            let is_palette = |lib: usize| {
                members.iter().find(|p| {
                    p.library == lib && p.number == member as u32 && p.kind == MemberKind::Palette
                })
            };
            let found = if library > 0 {
                is_palette(library as usize - 1)
            } else {
                is_palette(m.library).or_else(|| is_palette(0))
            };
            let p = found.ok_or_else(|| {
                Error::Malformed(format!("palette member {library}:{member} not found"))
            })?;
            let clut = p
                .child(b"CLUT")
                .ok_or_else(|| Error::Malformed(format!("palette member {member} has no CLUT")))?;
            Ok(read_clut(movie.chunk(clut as usize)?))
        }
    }
}

/// Decode a bitmap member to RGBA.
pub fn decode(movie: &Movie, members: &[Member], m: &Member) -> Result<Image> {
    if m.kind != MemberKind::Bitmap {
        return Err(Error::Unsupported(format!(
            "member {} is {:?}, not a bitmap",
            m.number, m.kind
        )));
    }
    let info = BitmapInfo::parse_for(m)?;
    let bitd = m.child(b"BITD").ok_or_else(|| {
        Error::Unsupported(format!(
            "bitmap member {} has no pixel data (linked external file?)",
            m.number
        ))
    })?;
    let palette = resolve_palette(movie, members, m, &info)?;
    decode_raw(&info, movie.chunk(bitd as usize)?, &palette)
}
