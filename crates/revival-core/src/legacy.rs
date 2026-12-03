//! Old disc image formats macOS no longer opens by itself, converted in pure
//! Rust into images hdiutil can mount:
//!
//! - raw CD images (`.bin`, 2352-byte sectors, as made by CDRWIN and many
//!   rippers): the 2048 bytes of user data of each sector are copied into an
//!   ISO-sized image. Mode 1 sectors keep them at offset 16, mode 2 form 1
//!   sectors at offset 24; which one is read from sector 16 (the volume
//!   descriptor), by its sync pattern and mode byte or, without sync, by where
//!   the `CD001` signature sits;
//! - CUE sheets: the `.bin` is looked for only in the sheet's own folder, by
//!   a plain file name, and its first data track is used (audio is ignored);
//! - Disk Copy 4.2 images (`.image`, `.dsk`), the floppy format of classic
//!   Mac OS: a 0x54-byte header, then the raw disk data, then tag bytes.
//!
//! All of these are untrusted files: every size is checked against the
//! file, the output never overwrites anything, and a failed conversion
//! leaves no partial file behind.

use crate::error::{Error, Result};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const RAW_SECTOR: u64 = 2352;
pub const COOKED_SECTOR: u64 = 2048;
/// Largest track converted. A CD holds at most about 900 MB of raw sectors.
pub const MAX_TRACK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Largest CUE sheet read.
pub const MAX_CUE_BYTES: u64 = 64 * 1024;
/// Largest Disk Copy 4.2 data fork (the format was made for floppies).
pub const MAX_DC42_BYTES: u64 = 1024 * 1024 * 1024;
/// Size of the Disk Copy 4.2 header.
pub const DC42_HEADER: usize = 0x54;

const SYNC: [u8; 12] = [
    0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0,
];

fn bad(msg: impl Into<String>) -> Error {
    Error::Malformed(msg.into())
}

// ---------- raw sectors ----------

/// Where the user data sits in a raw sector, judged from sector 16 (the
/// primary volume descriptor of an ISO 9660 disc). With a sync pattern the
/// mode byte decides (1: offset 16, 2: offset 24) and must agree with where
/// `CD001` is, if it is there at all (an HFS-only disc has none); without
/// one, the position of `CD001` decides.
pub fn raw_data_offset(sector16: &[u8]) -> Result<u64> {
    if sector16.len() < RAW_SECTOR as usize {
        return Err(bad("the raw CD image is too short to hold a volume"));
    }
    let at = |off: usize| sector16.get(off..off + 5) == Some(b"CD001");
    let by_signature = if at(17) {
        Some(16)
    } else if at(25) {
        Some(24)
    } else {
        None
    };
    if sector16[..12] == SYNC {
        let by_mode = match sector16[15] {
            1 => 16,
            2 => 24,
            m => return Err(bad(format!("raw CD sector of unknown mode {m}"))),
        };
        if by_signature.is_some_and(|o| o != by_mode) {
            return Err(bad(
                "the raw CD image's mode byte contradicts its volume descriptor",
            ));
        }
        return Ok(by_mode);
    }
    by_signature.ok_or_else(|| bad("not a raw CD image: no sync pattern and no ISO 9660 volume"))
}

/// Does `head` (the start of a file) look like raw 2352-byte CD sectors?
pub(crate) fn looks_raw(head: &[u8]) -> bool {
    let s16 = 16 * RAW_SECTOR as usize;
    head.get(s16..s16 + RAW_SECTOR as usize)
        .is_some_and(|s| raw_data_offset(s).is_ok())
}

/// How the sectors of a track are laid out: sector size and where the 2048
/// bytes of user data start, `None` to detect it from sector 16 (raw).
fn layout(mode: TrackMode) -> Result<(u64, Option<u64>)> {
    match mode {
        TrackMode::Mode1Raw | TrackMode::Mode2Raw => Ok((RAW_SECTOR, None)),
        TrackMode::Mode1Cooked => Ok((COOKED_SECTOR, Some(0))),
        TrackMode::Mode2Headerless => Ok((2336, Some(8))),
        TrackMode::Audio | TrackMode::Other => Err(bad("not a data track")),
    }
}

/// Write `dest` (which must not exist) with `write`; remove it again if
/// writing fails, so no partial file is left.
fn create_with(
    dest: &Path,
    write: impl FnOnce(&mut BufWriter<std::fs::File>) -> Result<u64>,
) -> Result<u64> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let r = write(&mut w).and_then(|n| {
        w.flush()?;
        Ok(n)
    });
    if r.is_err() {
        drop(w);
        let _ = std::fs::remove_file(dest);
    }
    r
}

/// Convert one data track to a cooked image at `dest` (which must not
/// exist). Returns the bytes written.
pub fn convert_track(track: &DataTrack, dest: &Path) -> Result<u64> {
    let (sector, offset) = layout(track.mode)?;
    let mut f = std::fs::File::open(&track.bin)?;
    let len = f.metadata()?.len();
    let end = track.end.map_or(len, |e| e.min(len));
    if track.start >= end {
        return Err(bad(
            "the data track is empty or starts past the end of its file",
        ));
    }
    let span = end - track.start;
    if span > MAX_TRACK_BYTES {
        return Err(bad(format!(
            "the data track is too large ({span} bytes; at most {MAX_TRACK_BYTES})"
        )));
    }
    let sectors = span / sector;
    let offset = match offset {
        Some(o) => o,
        None => {
            if sectors < 17 {
                return Err(bad("the raw CD image is too short to hold a volume"));
            }
            let mut s16 = vec![0u8; RAW_SECTOR as usize];
            f.seek(SeekFrom::Start(track.start + 16 * RAW_SECTOR))?;
            f.read_exact(&mut s16)?;
            raw_data_offset(&s16)?
        }
    };
    if sectors == 0 {
        return Err(bad("the data track holds no whole sector"));
    }
    f.seek(SeekFrom::Start(track.start))?;
    let mut r = BufReader::with_capacity(1 << 20, f);
    let mut buf = vec![0u8; sector as usize];
    let (o, n) = (offset as usize, COOKED_SECTOR as usize);
    create_with(dest, |w| {
        for _ in 0..sectors {
            r.read_exact(&mut buf)?;
            w.write_all(&buf[o..o + n])?;
        }
        Ok(sectors * COOKED_SECTOR)
    })
}

/// Convert a whole raw `.bin` (2352-byte sectors) to a cooked image at
/// `dest` (which must not exist). A trailing partial sector is ignored.
pub fn bin_to_iso(bin: &Path, dest: &Path) -> Result<u64> {
    convert_track(
        &DataTrack {
            bin: bin.to_path_buf(),
            mode: TrackMode::Mode1Raw,
            start: 0,
            end: None,
        },
        dest,
    )
}

// ---------- CUE sheets ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackMode {
    /// `MODE1/2352` (raw sectors; mode 1 or 2 is read from the data).
    Mode1Raw,
    /// `MODE2/2352`.
    Mode2Raw,
    /// `MODE1/2048`: already cooked.
    Mode1Cooked,
    /// `MODE2/2336`: mode 2 without sync and header.
    Mode2Headerless,
    Audio,
    /// Anything else (CD+G, CD-i, ...): not read.
    Other,
}

impl TrackMode {
    fn parse(s: &str) -> Self {
        match s.to_ascii_uppercase().as_str() {
            "MODE1/2352" => TrackMode::Mode1Raw,
            "MODE2/2352" => TrackMode::Mode2Raw,
            "MODE1/2048" => TrackMode::Mode1Cooked,
            "MODE2/2336" => TrackMode::Mode2Headerless,
            "AUDIO" => TrackMode::Audio,
            _ => TrackMode::Other,
        }
    }

    fn is_data(self) -> bool {
        !matches!(self, TrackMode::Audio | TrackMode::Other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTrack {
    /// The file it is in, as written in the sheet.
    pub file: String,
    /// `BINARY` (rather than WAVE, MP3, ...).
    pub binary: bool,
    pub number: u32,
    pub mode: TrackMode,
    /// `INDEX 00` and `INDEX 01`, in frames (1/75 s, one sector each).
    pub index0: Option<u64>,
    pub index1: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub tracks: Vec<CueTrack>,
}

/// `mm:ss:ff` to frames.
fn msf(s: &str) -> Result<u64> {
    let parts: Vec<&str> = s.split(':').collect();
    let [m, sec, f] = parts.as_slice() else {
        return Err(bad(format!("bad CUE time {s:?}")));
    };
    let num = |p: &str, max: u64| -> Result<u64> {
        if p.is_empty() || p.len() > 4 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad(format!("bad CUE time {s:?}")));
        }
        let v: u64 = p.parse().map_err(|_| bad(format!("bad CUE time {s:?}")))?;
        if v >= max {
            return Err(bad(format!("bad CUE time {s:?}")));
        }
        Ok(v)
    };
    Ok((num(m, 10_000)? * 60 + num(sec, 60)?) * 75 + num(f, 75)?)
}

/// Read a CUE sheet. Only FILE, TRACK and INDEX matter; other commands are
/// skipped. Every track needs an `INDEX 01`.
pub fn parse_cue(text: &str) -> Result<Cue> {
    if text.contains('\0') {
        return Err(bad("not a CUE sheet (binary data)"));
    }
    let mut file: Option<(String, bool)> = None;
    let mut tracks: Vec<CueTrack> = Vec::new();
    let mut index1_seen: Vec<bool> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match cmd.to_ascii_uppercase().as_str() {
            "FILE" => {
                let (name, kind) = if let Some(q) = rest.strip_prefix('"') {
                    let close = q
                        .find('"')
                        .ok_or_else(|| bad("CUE FILE name without closing quote"))?;
                    (q[..close].to_owned(), q[close + 1..].trim())
                } else {
                    let (n, k) = rest
                        .rsplit_once(char::is_whitespace)
                        .ok_or_else(|| bad("CUE FILE without a type"))?;
                    (n.trim().to_owned(), k.trim())
                };
                if kind.is_empty() {
                    return Err(bad("CUE FILE without a type"));
                }
                file = Some((name, kind.eq_ignore_ascii_case("BINARY")));
            }
            "TRACK" => {
                let Some((name, binary)) = &file else {
                    return Err(bad("CUE TRACK before any FILE"));
                };
                let mut it = rest.split_whitespace();
                let number = it
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .filter(|n| (1..=99).contains(n))
                    .ok_or_else(|| bad("bad CUE TRACK number"))?;
                let mode = TrackMode::parse(it.next().unwrap_or(""));
                if tracks.len() >= 99 {
                    return Err(bad("too many CUE tracks"));
                }
                tracks.push(CueTrack {
                    file: name.clone(),
                    binary: *binary,
                    number,
                    mode,
                    index0: None,
                    index1: 0,
                });
                index1_seen.push(false);
            }
            "INDEX" => {
                let (Some(t), Some(seen)) = (tracks.last_mut(), index1_seen.last_mut()) else {
                    return Err(bad("CUE INDEX before any TRACK"));
                };
                let mut it = rest.split_whitespace();
                let n = it
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .ok_or_else(|| bad("bad CUE INDEX number"))?;
                let at = msf(it.next().unwrap_or(""))?;
                match n {
                    0 => t.index0 = Some(at),
                    1 => {
                        t.index1 = at;
                        *seen = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if tracks.is_empty() {
        return Err(bad("the CUE sheet lists no track"));
    }
    if index1_seen.contains(&false) {
        return Err(bad("a CUE track has no INDEX 01"));
    }
    Ok(Cue { tracks })
}

/// The part of a file holding one data track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataTrack {
    /// Canonical path of the image file.
    pub bin: PathBuf,
    pub mode: TrackMode,
    /// Byte range of the track; `end: None` runs to the end of the file.
    pub start: u64,
    pub end: Option<u64>,
}

/// A file name from a CUE sheet, accepted only as a plain name.
fn plain_name(name: &str) -> Option<&str> {
    let ok = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0']);
    ok.then_some(name)
}

/// The first data track of the CUE sheet at `cue`, with its image file
/// found next to the sheet: the name must be a plain file name, and the
/// file it resolves to (after links) must be in the sheet's own folder.
pub fn cue_data_track(cue: &Path) -> Result<DataTrack> {
    let cue = cue.canonicalize()?;
    let len = std::fs::metadata(&cue)?.len();
    if len > MAX_CUE_BYTES {
        return Err(bad("the CUE sheet is too large"));
    }
    let text = String::from_utf8_lossy(&std::fs::read(&cue)?).into_owned();
    let sheet = parse_cue(&text)?;
    let (i, track) = sheet
        .tracks
        .iter()
        .enumerate()
        .find(|(_, t)| t.mode.is_data() && t.binary)
        .ok_or_else(|| bad("the CUE sheet has no data track (audio CDs hold no Director work)"))?;
    let shown = crate::text::for_terminal(&track.file, 200);
    let name = plain_name(&track.file).ok_or_else(|| {
        Error::Unsupported(format!(
            "the CUE sheet names {shown:?}; only a file in the sheet's own folder is read"
        ))
    })?;
    let dir = cue
        .parent()
        .ok_or_else(|| bad("the CUE sheet has no folder"))?;
    let bin = dir.join(name).canonicalize().map_err(|_| {
        Error::Unsupported(format!(
            "the CUE sheet names {shown:?}, which is not next to it in {}",
            dir.display()
        ))
    })?;
    if bin.parent() != Some(dir) || !bin.is_file() {
        return Err(Error::Unsupported(format!(
            "the CUE sheet names {shown:?}, which is not a file in the sheet's own folder"
        )));
    }
    let (sector, _) = layout(track.mode)?;
    let start = track
        .index1
        .checked_mul(sector)
        .ok_or_else(|| bad("CUE track offset out of range"))?;
    // the track ends where the next one in the same file begins
    let end = sheet.tracks[i + 1..]
        .iter()
        .find(|t| t.file == track.file)
        .map(|t| t.index0.unwrap_or(t.index1).saturating_mul(sector));
    if end.is_some_and(|e| e <= start) {
        return Err(bad("CUE tracks out of order"));
    }
    Ok(DataTrack {
        bin,
        mode: track.mode,
        start,
        end,
    })
}

/// Is `head` (a whole small file) a CUE sheet?
pub(crate) fn looks_like_cue(head: &[u8], len: u64) -> bool {
    len <= MAX_CUE_BYTES
        && !head.contains(&0)
        && parse_cue(&String::from_utf8_lossy(head)).is_ok_and(|c| !c.tracks.is_empty())
}

// ---------- Disk Copy 4.2 ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskCopy42 {
    /// The disk name (Mac Roman).
    pub name: String,
    pub data_size: u32,
    pub tag_size: u32,
    /// 0: 400K, 1: 800K, 2: 720K, 3: 1440K.
    pub disk_format: u8,
}

/// Read and check a Disk Copy 4.2 header against the length of its file:
/// a name of 1 to 63 bytes, the magic 0x0100 at 0x52, data a whole number of
/// 512-byte blocks, tags 12 bytes per block at most, and data and tags
/// within the file.
pub fn parse_dc42(head: &[u8], file_len: u64) -> Result<DiskCopy42> {
    let h = head
        .get(..DC42_HEADER)
        .ok_or_else(|| bad("too short for a Disk Copy 4.2 header"))?;
    if h[0x52..0x54] != [0x01, 0x00] {
        return Err(bad("no Disk Copy 4.2 signature"));
    }
    let name_len = usize::from(h[0]);
    if !(1..=63).contains(&name_len) {
        return Err(bad("bad Disk Copy 4.2 disk name"));
    }
    let be = |o: usize| u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let (data_size, tag_size) = (be(0x40), be(0x44));
    if data_size == 0 || data_size % 512 != 0 || u64::from(data_size) > MAX_DC42_BYTES {
        return Err(bad(format!("bad Disk Copy 4.2 data size {data_size}")));
    }
    if tag_size % 12 != 0 || tag_size / 12 > data_size / 512 {
        return Err(bad(format!("bad Disk Copy 4.2 tag size {tag_size}")));
    }
    let needed = DC42_HEADER as u64 + u64::from(data_size) + u64::from(tag_size);
    if needed > file_len {
        return Err(Error::Truncated {
            what: "Disk Copy 4.2 image",
            offset: DC42_HEADER,
            needed: usize::try_from(needed).unwrap_or(usize::MAX),
            available: usize::try_from(file_len).unwrap_or(usize::MAX),
        });
    }
    let (name, _, _) = encoding_rs::MACINTOSH.decode(&h[1..1 + name_len]);
    Ok(DiskCopy42 {
        name: name.into_owned(),
        data_size,
        tag_size,
        disk_format: h[0x50],
    })
}

/// Copy the disk data of the Disk Copy 4.2 image at `src` into a raw image
/// at `dest` (which must not exist).
pub fn dc42_to_raw(src: &Path, dest: &Path) -> Result<DiskCopy42> {
    let mut f = std::fs::File::open(src)?;
    let len = f.metadata()?.len();
    let mut head = [0u8; DC42_HEADER];
    f.read_exact(&mut head)
        .map_err(|_| bad("too short for a Disk Copy 4.2 header"))?;
    let h = parse_dc42(&head, len)?;
    let mut data = BufReader::with_capacity(1 << 20, f).take(u64::from(h.data_size));
    create_with(dest, |w| {
        let n = std::io::copy(&mut data, w)?;
        if n != u64::from(h.data_size) {
            return Err(bad("the Disk Copy 4.2 image ended early"));
        }
        Ok(n)
    })?;
    Ok(h)
}

/// What kind of Mac volume a raw disk image holds, from the signature at
/// byte 1024.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacVolume {
    /// The Macintosh File System of 400K disks (1984-1986).
    Mfs,
    /// HFS ("standard"), as on 800K and 1.4 MB disks and older CDs.
    Hfs,
    HfsPlus,
    Unknown,
}

pub fn mac_volume(raw: &Path) -> MacVolume {
    let mut sig = [0u8; 2];
    let ok = std::fs::File::open(raw)
        .and_then(|mut f| {
            f.seek(SeekFrom::Start(1024))?;
            f.read_exact(&mut sig)
        })
        .is_ok();
    match (ok, &sig) {
        (true, [0xD2, 0xD7]) => MacVolume::Mfs,
        (true, b"BD") => MacVolume::Hfs,
        (true, b"H+" | b"HX") => MacVolume::HfsPlus,
        _ => MacVolume::Unknown,
    }
}
