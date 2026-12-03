//! The chunk structure of an uncompressed Director movie or cast.
//!
//! Layout: a RIFX (big-endian) or XFIR (little-endian) header, an `imap`
//! pointing at the `mmap` (the table of every chunk's tag, length and offset),
//! and the chunks themselves. In little-endian files the four-character tags
//! are stored reversed; [`FourCC`] values here are always in reading order
//! ("CASt", not "tSAC"). `KEY*` maps chunks to their owners (for example a
//! BITD to its CASt) and `CAS*` lists the CASt chunks of one cast library.
//!
//! Every length and offset is checked against the input before it is used;
//! a file that lies about them gives an error, never a panic or a large
//! allocation. Compressed Shockwave files (FGDM/FGDC) are not read here.

use crate::container::Endian;
use crate::error::{Error, Result, slice};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCC(pub [u8; 4]);

impl fmt::Display for FourCC {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &b in &self.0 {
            if (0x20..0x7f).contains(&b) {
                write!(f, "{}", b as char)?;
            } else {
                write!(f, "\\x{b:02x}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for FourCC {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FourCC(\"{self}\")")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapEntry {
    pub fourcc: FourCC,
    pub len: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEntry {
    /// The owned chunk (index into the mmap).
    pub section: u32,
    /// The owner: a CASt chunk index, or a cast library id for CAS*.
    pub parent: u32,
    pub fourcc: FourCC,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastList {
    /// Cast library id (KEY* parent of the CAS* chunk).
    pub library: u32,
    /// mmap index of the CAS* chunk.
    pub section: u32,
    /// mmap index of the CASt chunk for member slot `i + 1`; 0 = empty slot.
    pub members: Vec<u32>,
}

#[derive(Debug)]
pub struct Movie<'a> {
    data: &'a [u8],
    pub endian: Endian,
    pub form: FourCC,
    entries: Vec<MapEntry>,
}

struct Reader<'a> {
    data: &'a [u8],
    endian: Endian,
}

impl Reader<'_> {
    fn u16(&self, at: usize, what: &'static str) -> Result<u16> {
        let b = slice(self.data, at, 2, what)?;
        let b = [b[0], b[1]];
        Ok(match self.endian {
            Endian::Big => u16::from_be_bytes(b),
            Endian::Little => u16::from_le_bytes(b),
        })
    }
    fn u32(&self, at: usize, what: &'static str) -> Result<u32> {
        let b = slice(self.data, at, 4, what)?;
        let b = [b[0], b[1], b[2], b[3]];
        Ok(match self.endian {
            Endian::Big => u32::from_be_bytes(b),
            Endian::Little => u32::from_le_bytes(b),
        })
    }
    fn fourcc(&self, at: usize, what: &'static str) -> Result<FourCC> {
        let b = slice(self.data, at, 4, what)?;
        Ok(FourCC(match self.endian {
            Endian::Big => [b[0], b[1], b[2], b[3]],
            Endian::Little => [b[3], b[2], b[1], b[0]],
        }))
    }
}

/// Validate a (count x stride) table starting at `at` inside `body` before allocating.
fn table_fits(
    body_len: usize,
    at: usize,
    count: usize,
    stride: usize,
    what: &'static str,
) -> Result<()> {
    let need = count.checked_mul(stride).and_then(|n| n.checked_add(at));
    match need {
        Some(n) if n <= body_len => Ok(()),
        _ => Err(Error::Malformed(format!(
            "{what}: {count} entries of {stride} bytes do not fit in {body_len} bytes"
        ))),
    }
}

impl<'a> Movie<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let head = slice(data, 0, 12, "movie header")?;
        let endian = match &head[..4] {
            b"RIFX" => Endian::Big,
            b"XFIR" => Endian::Little,
            _ => return Err(Error::Unsupported("not a RIFX/XFIR file".into())),
        };
        let r = Reader { data, endian };
        let form = r.fourcc(8, "form type")?;
        match &form.0 {
            b"MV93" | b"MC95" => {}
            b"FGDM" | b"FGDC" => {
                return Err(Error::Unsupported(
                    "compressed Shockwave file; decompress it with ProjectorRays first".into(),
                ));
            }
            _ => return Err(Error::Unsupported(format!("unknown form type {form}"))),
        }
        if r.fourcc(12, "imap")?.0 != *b"imap" {
            return Err(Error::Malformed("no imap at offset 12".into()));
        }
        let mmap = r.u32(24, "imap mmap offset")? as usize;
        if r.fourcc(mmap, "mmap tag")?.0 != *b"mmap" {
            return Err(Error::Malformed(format!(
                "imap points at {mmap}, which is not an mmap"
            )));
        }
        let body_len = r.u32(mmap + 4, "mmap length")? as usize;
        let body = mmap + 8;
        slice(data, body, body_len, "mmap body")?;
        let header_len = r.u16(body, "mmap header length")? as usize;
        let entry_len = r.u16(body + 2, "mmap entry length")? as usize;
        let used = r.u32(body + 8, "mmap used entries")? as usize;
        if entry_len < 12 {
            return Err(Error::Malformed(format!(
                "mmap entry length {entry_len} too small"
            )));
        }
        table_fits(body_len, header_len, used, entry_len, "mmap")?;
        let entries = (0..used)
            .map(|i| {
                let at = body + header_len + i * entry_len;
                Ok(MapEntry {
                    fourcc: r.fourcc(at, "mmap entry")?,
                    len: r.u32(at + 4, "mmap entry")?,
                    offset: r.u32(at + 8, "mmap entry")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Movie {
            data,
            endian,
            form,
            entries,
        })
    }

    fn reader(&self) -> Reader<'a> {
        Reader {
            data: self.data,
            endian: self.endian,
        }
    }

    pub fn entries(&self) -> &[MapEntry] {
        &self.entries
    }

    pub fn entry(&self, id: usize) -> Option<&MapEntry> {
        self.entries.get(id)
    }

    /// mmap indices of every chunk with this tag.
    pub fn ids_of(&self, fourcc: FourCC) -> impl Iterator<Item = usize> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter(move |(_, e)| e.fourcc == fourcc)
            .map(|(i, _)| i)
    }

    /// The body of chunk `id`, after checking that the bytes at its offset carry
    /// the tag and length the mmap promised.
    pub fn chunk(&self, id: usize) -> Result<&'a [u8]> {
        let e = self
            .entry(id)
            .ok_or_else(|| Error::Malformed(format!("no chunk with id {id}")))?;
        let at = e.offset as usize;
        let r = self.reader();
        let tag = r.fourcc(at, "chunk header")?;
        let len = r.u32(at + 4, "chunk header")?;
        if tag != e.fourcc {
            return Err(Error::Malformed(format!(
                "chunk {id} at {at}: mmap says {}, file has {tag}",
                e.fourcc
            )));
        }
        if len != e.len {
            return Err(Error::Malformed(format!(
                "chunk {id} ({tag}) at {at}: mmap length {}, header length {len}",
                e.len
            )));
        }
        slice(self.data, at + 8, len as usize, "chunk body")
    }

    /// The stage size (width, height) from the config chunk's movie rect
    /// (big-endian i16 top, left, bottom, right at offset 4), if plausible.
    pub fn stage_size(&self) -> Option<(u32, u32)> {
        let id = self
            .ids_of(FourCC(*b"DRCF"))
            .chain(self.ids_of(FourCC(*b"VWCF")))
            .next()?;
        let body = self.chunk(id).ok()?;
        let word = |at: usize| {
            Some(i32::from(i16::from_be_bytes([
                *body.get(at)?,
                *body.get(at + 1)?,
            ])))
        };
        let (top, left, bottom, right) = (word(4)?, word(6)?, word(8)?, word(10)?);
        let (w, h) = (right - left, bottom - top);
        ((1..=8192).contains(&w) && (1..=8192).contains(&h)).then_some((w as u32, h as u32))
    }

    /// The Director version that saved the movie, as ProjectorRays reports it
    /// (400, 404, 500, 600, 700, 800, 850, 1000, 1100, 1150, 1200), from the
    /// big-endian file version at offset 36 of the DRCF/VWCF config chunk.
    pub fn director_version(&self) -> Option<u32> {
        let id = self
            .ids_of(FourCC(*b"DRCF"))
            .chain(self.ids_of(FourCC(*b"VWCF")))
            .next()?;
        let body = self.chunk(id).ok()?;
        let raw = u32::from(u16::from_be_bytes([*body.get(36)?, *body.get(37)?]));
        let table: &[(u32, u32)] = &[
            (1951, 1200),
            (1922, 1150),
            (1921, 1100),
            (1851, 1000),
            (1700, 850),
            (1410, 800),
            (1224, 700),
            (1218, 600),
            (1201, 500),
            (1117, 404),
            (1115, 400),
            (1029, 310),
            (1028, 300),
        ];
        Some(
            table
                .iter()
                .find(|&&(min, _)| raw >= min)
                .map_or(200, |&(_, v)| v),
        )
    }

    /// The KEY* table: which chunk belongs to which owner.
    pub fn key_table(&self) -> Result<Vec<KeyEntry>> {
        let id = self
            .ids_of(FourCC(*b"KEY*"))
            .next()
            .ok_or_else(|| Error::Malformed("no KEY* chunk".into()))?;
        let body = self.chunk(id)?;
        let r = Reader {
            data: body,
            endian: self.endian,
        };
        let header_len = r.u16(0, "KEY* header")? as usize;
        let entry_len = r.u16(2, "KEY* header")? as usize;
        let used = r.u32(8, "KEY* used count")? as usize;
        if entry_len < 12 {
            return Err(Error::Malformed(format!(
                "KEY* entry length {entry_len} too small"
            )));
        }
        table_fits(body.len(), header_len, used, entry_len, "KEY*")?;
        (0..used)
            .map(|i| {
                let at = header_len + i * entry_len;
                Ok(KeyEntry {
                    section: r.u32(at, "KEY* entry")?,
                    parent: r.u32(at + 4, "KEY* entry")?,
                    fourcc: r.fourcc(at + 8, "KEY* entry")?,
                })
            })
            .collect()
    }

    /// Every cast library's member list (CAS* chunks, always big-endian).
    pub fn cast_lists(&self) -> Result<Vec<CastList>> {
        self.key_table()?
            .into_iter()
            .filter(|k| k.fourcc.0 == *b"CAS*")
            .map(|k| {
                let body = self.chunk(k.section as usize)?;
                let members = body
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_be_bytes(*b))
                    .collect();
                Ok(CastList {
                    library: k.parent,
                    section: k.section,
                    members,
                })
            })
            .collect()
    }
}
