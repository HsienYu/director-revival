//! Cast members: kind, name, and the chunks that hang off them.
//!
//! Both CASt layouts are decoded (see [`Layout`]); which one applies follows
//! the Director version in the movie's config chunk. A member whose header
//! does not fit is listed as [`MemberKind::Unparsed`] with no data.

use crate::container::Endian;
use crate::error::{Error, Result};
use crate::riff::{FourCC, Movie};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    Bitmap,
    FilmLoop,
    Field,
    Palette,
    Picture,
    Sound,
    Button,
    Shape,
    Movie,
    DigitalVideo,
    Script,
    Text,
    Ole,
    Transition,
    Xtra,
    /// A member whose CASt header could not be parsed in either layout.
    Unparsed,
    Unknown(u32),
}

impl MemberKind {
    fn from_id(id: u32) -> Self {
        use MemberKind::*;
        match id {
            1 => Bitmap,
            2 => FilmLoop,
            3 => Field,
            4 => Palette,
            5 => Picture,
            6 => Sound,
            7 => Button,
            8 => Shape,
            9 => Movie,
            10 => DigitalVideo,
            11 => Script,
            12 => Text,
            13 => Ole,
            14 => Transition,
            15 => Xtra,
            other => Unknown(other),
        }
    }
}

/// Which CASt layout a member was read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Director 4: u16 specific length, u32 info length, u8 type, optional
    /// u8 flags, the rest of the specific data, then info.
    D4,
    /// Director 5 and later: u32 type, u32 info length, u32 specific length,
    /// info, then specific data.
    D5,
}

#[derive(Debug, Clone)]
pub struct Member<'a> {
    /// Index of the cast library: 0-based castLib number (MCsL order).
    pub library: usize,
    /// 1-based member number within its library.
    pub number: u32,
    /// mmap index of the CASt chunk.
    pub section: u32,
    pub kind: MemberKind,
    pub layout: Layout,
    pub name: String,
    pub info: &'a [u8],
    pub specific: &'a [u8],
    /// Chunks owned by this member (BITD, CLUT, STXT, snd , ...), by tag.
    pub children: HashMap<FourCC, u32>,
    /// For media linked to an external file: the path recorded when the
    /// movie was authored (Windows `C:\\...` or Mac `Disk:Folder:...` form).
    pub linked_file: Option<String>,
}

impl Member<'_> {
    pub fn child(&self, tag: &[u8; 4]) -> Option<u32> {
        self.children.get(&FourCC(*tag)).copied()
    }
}

/// A Pascal string item (length byte, bytes, optional NUL), decoded.
fn pascal(item: &[u8], endian: Endian) -> String {
    match item.split_first() {
        Some((&len, rest)) => crate::text::decode(
            &rest[..(len as usize).min(rest.len())],
            crate::text::default_encoding(endian),
        ),
        None => String::new(),
    }
}

/// Name (item 1) and linked file (items 2 directory and 3 file name) from a
/// member's info list.
fn info_fields(info: &[u8], endian: Endian) -> (String, Option<String>) {
    let Some(items) = list_items(info) else {
        return (String::new(), None);
    };
    let text = |i: usize| {
        items
            .get(i)
            .map(|it| pascal(it, endian))
            .unwrap_or_default()
    };
    let (dir, file) = (text(2), text(3));
    let linked = (!file.is_empty()).then(|| {
        if dir.is_empty() {
            file.clone()
        } else {
            let sep = if dir.contains('\\') { '\\' } else { ':' };
            format!("{}{sep}{file}", dir.trim_end_matches(['\\', ':']))
        }
    });
    (text(1), linked)
}

/// (kind, info, specific) of a CASt chunk.
type Parsed<'a> = (MemberKind, &'a [u8], &'a [u8]);

/// Director 5+ CASt header, if its lengths fit the chunk.
pub fn parse_d5_header(body: &[u8]) -> Option<Parsed<'_>> {
    let word = |i: usize| {
        body.get(i..i + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (kind, info_len, spec_len) = (word(0)?, word(4)? as usize, word(8)? as usize);
    let end = 12usize.checked_add(info_len)?.checked_add(spec_len)?;
    if kind >= 64 || end > body.len() {
        return None;
    }
    Some((
        MemberKind::from_id(kind),
        &body[12..12 + info_len],
        &body[12 + info_len..end],
    ))
}

/// Director 4 CASt header, if its lengths fit the chunk. The type byte and
/// the optional flags byte count towards the specific length.
pub fn parse_d4_header(body: &[u8]) -> Option<Parsed<'_>> {
    let spec_len = usize::from(u16::from_be_bytes([*body.first()?, *body.get(1)?]));
    let info_len = u32::from_be_bytes(body.get(2..6)?.try_into().ok()?) as usize;
    let end = 6usize.checked_add(spec_len)?.checked_add(info_len)?;
    if spec_len == 0 || end > body.len() {
        return None;
    }
    let kind = MemberKind::from_id(u32::from(body[6]));
    let specific = if spec_len > 1 {
        &body[8..6 + spec_len]
    } else {
        &body[7..7]
    };
    Some((kind, &body[6 + spec_len..end], specific))
}

/// Every member of every cast library.
pub fn members<'a>(movie: &Movie<'a>) -> Result<Vec<Member<'a>>> {
    let key = movie.key_table()?;
    let mut owned: HashMap<u32, HashMap<FourCC, u32>> = HashMap::new();
    for k in &key {
        owned
            .entry(k.parent)
            .or_default()
            .insert(k.fourcc, k.section);
    }
    let lists = ordered_cast_lists(movie)?;
    // the layout follows the saving version; without a config chunk, try both
    let d4 = movie.director_version().map(|v| v < 500);
    let mut out = Vec::new();
    for (library, list) in lists.iter().enumerate() {
        for (slot, &section) in list.members.iter().enumerate() {
            if section == 0 {
                continue;
            }
            let body = movie.chunk(section as usize)?;
            let parsed = match d4 {
                Some(true) => parse_d4_header(body).map(|p| (p, Layout::D4)),
                Some(false) => parse_d5_header(body).map(|p| (p, Layout::D5)),
                None => parse_d5_header(body)
                    .map(|p| (p, Layout::D5))
                    .or_else(|| parse_d4_header(body).map(|p| (p, Layout::D4))),
            };
            let fallback_layout = if d4 == Some(true) {
                Layout::D4
            } else {
                Layout::D5
            };
            let ((kind, info, specific), layout) = parsed.unwrap_or((
                (MemberKind::Unparsed, &body[..0], &body[..0]),
                fallback_layout,
            ));
            let (name, linked) = info_fields(info, movie.endian);
            out.push(Member {
                library,
                number: slot as u32 + 1,
                section,
                kind,
                layout,
                name,
                linked_file: linked,
                info,
                specific,
                children: owned.remove(&section).unwrap_or_default(),
            });
        }
    }
    Ok(out)
}

/// One "list" structure (used by member info and MCsL): at the data offset,
/// u16 count, u32 offsets[count], u32 items length, then the items.
fn list_items(body: &[u8]) -> Option<Vec<&[u8]>> {
    let be32 = |at: usize| {
        body.get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let off = be32(0)?;
    let n = body
        .get(off..off + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]) as usize)?;
    let offsets = (0..n)
        .map(|i| be32(off + 2 + 4 * i))
        .collect::<Option<Vec<_>>>()?;
    let items_len = be32(off + 2 + 4 * n)?;
    let base = off + 2 + 4 * n + 4;
    let items = body.get(base..base.checked_add(items_len)?)?;
    (0..n)
        .map(|i| {
            let end = offsets.get(i + 1).copied().unwrap_or(items.len());
            items.get(offsets[i]..end)
        })
        .collect()
}

/// MCsL entries (library id, name) in cast-library order, i.e. the order of
/// Lingo's castLib numbers. Empty when the movie has no MCsL (Director 4).
fn mcsl_entries(movie: &Movie) -> Result<Vec<(u32, String)>> {
    let Some(id) = movie.ids_of(FourCC(*b"MCsL")).next() else {
        return Ok(Vec::new());
    };
    let body = movie.chunk(id)?;
    let per_cast = body
        .get(8..10)
        .map_or(4, |b| u16::from_be_bytes([b[0], b[1]]) as usize)
        .max(1);
    let Some(items) = list_items(body) else {
        return Err(Error::Malformed("MCsL list does not fit its chunk".into()));
    };
    let mut out = Vec::new();
    for group in items.get(1..).unwrap_or_default().chunks(per_cast) {
        let name = group
            .first()
            .and_then(|n| n.split_first())
            .map(|(&len, rest)| {
                crate::text::decode(
                    &rest[..(len as usize).min(rest.len())],
                    crate::text::default_encoding(movie.endian),
                )
            });
        let lib_id = group
            .get(3)
            .and_then(|r| r.get(4..8))
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        if let (Some(name), Some(lib_id)) = (name, lib_id) {
            out.push((lib_id, name));
        }
    }
    Ok(out)
}

/// Cast lists in castLib order: MCsL order when present, then any others by id.
fn ordered_cast_lists(movie: &Movie) -> Result<Vec<crate::riff::CastList>> {
    let order: Vec<u32> = mcsl_entries(movie)?.into_iter().map(|(id, _)| id).collect();
    let mut lists = movie.cast_lists()?;
    lists.sort_by_key(|l| {
        (
            order
                .iter()
                .position(|&id| id == l.library)
                .unwrap_or(usize::MAX),
            l.library,
        )
    });
    Ok(lists)
}

/// Cast library names, in the same order as [`members`]' `library` index
/// (index 0 is castLib 1). Movies without a cast list (Director 4) have one
/// library, "Internal".
pub fn library_names(movie: &Movie) -> Result<Vec<String>> {
    let names: HashMap<u32, String> = mcsl_entries(movie)?.into_iter().collect();
    Ok(ordered_cast_lists(movie)?
        .iter()
        .enumerate()
        .map(|(i, l)| match names.get(&l.library) {
            Some(n) if !n.is_empty() => n.clone(),
            _ if i == 0 => "Internal".to_owned(),
            _ => format!("Cast {}", i + 1),
        })
        .collect())
}
