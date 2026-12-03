//! Find and extract Director movies inside projectors and wrappers.
//!
//! Supported containers: classic Mac OS projector data forks (68k/PPC/FAT),
//! Mac OS X/macOS `.app` bundles and Mach-O projectors, Windows `.exe`
//! projectors (16/32-bit), standalone movies and casts, and MacBinary II/III
//! wrappers around any of these.
//!
//! An uncompressed movie embedded in a projector keeps the absolute file
//! offsets it had inside the projector (verified on all 43 such movies in the
//! version-matrix spike). It cannot simply be sliced out, so [`extract`] keeps
//! the whole container and replaces only its first 32 bytes with a RIFX/XFIR
//! header whose `imap` points at the embedded movie's `mmap`. Compressed
//! (Shockwave) movies are self-contained and are sliced.
//!
//! Container layout knowledge ported from unpacker.py (MIT, (c) 2023
//! 59de44955ebd, <https://github.com/59de44955ebd/unpacker.py>).

use crate::error::{Error, Result, slice};
use std::fs;
use std::path::Path;

/// Projectors larger than this are refused rather than read into memory.
pub const MAX_INPUT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerKind {
    /// Classic Mac OS projector data fork (68k, PPC or FAT).
    MacClassic,
    /// Mac OS X / macOS Mach-O projector executable.
    MacMachO,
    /// `.app` bundle; the data is its `Contents/MacOS` executable.
    MacAppBundle,
    /// Windows projector (16- or 32-bit).
    WindowsExe,
    /// A standalone movie or cast file (RIFX/XFIR at offset 0).
    Standalone,
    /// MacBinary II/III wrapper; see [`unwrap_macbinary`].
    MacBinary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    Big,
    Little,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddedKind {
    Movie,
    Cast,
    ShockwaveMovie,
    ShockwaveCast,
}

impl EmbeddedKind {
    /// Conventional file extension for an extracted file of this kind.
    pub fn extension(self) -> &'static str {
        match self {
            EmbeddedKind::Movie => "dxr",
            EmbeddedKind::Cast => "cxt",
            EmbeddedKind::ShockwaveMovie => "dcr",
            EmbeddedKind::ShockwaveCast => "cct",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Embedded {
    pub offset: usize,
    pub endian: Endian,
    pub kind: EmbeddedKind,
}

#[derive(Debug)]
pub struct Container {
    pub kind: ContainerKind,
    pub data: Vec<u8>,
}

/// (tag, form type, endian, kind): the four-byte form type follows the size field.
const FORMS: &[(&[u8; 4], &[u8; 4], Endian, EmbeddedKind)] = &[
    (b"RIFX", b"MV93", Endian::Big, EmbeddedKind::Movie),
    (b"RIFX", b"MC95", Endian::Big, EmbeddedKind::Cast),
    (b"RIFX", b"FGDM", Endian::Big, EmbeddedKind::ShockwaveMovie),
    (b"RIFX", b"FGDC", Endian::Big, EmbeddedKind::ShockwaveCast),
    (b"XFIR", b"39VM", Endian::Little, EmbeddedKind::Movie),
    (b"XFIR", b"59CM", Endian::Little, EmbeddedKind::Cast),
    (
        b"XFIR",
        b"MDGF",
        Endian::Little,
        EmbeddedKind::ShockwaveMovie,
    ),
    (
        b"XFIR",
        b"CDGF",
        Endian::Little,
        EmbeddedKind::ShockwaveCast,
    ),
];

fn form_at(data: &[u8], i: usize) -> Option<(Endian, EmbeddedKind)> {
    let tag = data.get(i..i + 4)?;
    let form = data.get(i + 8..i + 12)?;
    FORMS
        .iter()
        .find(|(t, f, _, _)| tag == &t[..] && form == &f[..])
        .map(|&(_, _, e, k)| (e, k))
}

/// Identify the container type from its bytes.
pub fn detect(data: &[u8]) -> Result<ContainerKind> {
    if is_macbinary(data) {
        return Ok(ContainerKind::MacBinary);
    }
    let head = data
        .get(..4)
        .ok_or_else(|| Error::Unsupported("input shorter than 4 bytes".into()))?;
    if &head[..2] == b"MZ" {
        return Ok(ContainerKind::WindowsExe);
    }
    if &head[..2] == b"PJ" || &head[2..] == b"JP" || head == b"Joy!" {
        return Ok(ContainerKind::MacClassic);
    }
    if matches!(
        head,
        [0xca, 0xfe, 0xba, 0xbe] | [0xce, 0xfa, 0xed, 0xfe] | [0xcf, 0xfa, 0xed, 0xfe]
    ) {
        return Ok(ContainerKind::MacMachO);
    }
    if head == b"RIFX" || head == b"XFIR" {
        // A classic Mac projector data fork can also start with RIFX (form APPL).
        return Ok(if form_at(data, 0).is_some() {
            ContainerKind::Standalone
        } else {
            ContainerKind::MacClassic
        });
    }
    Err(Error::Unsupported(
        "not a Director projector, movie or cast".into(),
    ))
}

/// Open a file or `.app` bundle and return the bytes that hold the movies,
/// with any MacBinary wrapper removed.
pub fn open(path: &Path) -> Result<Container> {
    let is_app = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    if is_app && path.is_dir() {
        let exe = bundle_executable(path)?;
        return Ok(Container {
            kind: ContainerKind::MacAppBundle,
            data: read_limited(&exe)?,
        });
    }
    let data = read_limited(path)?;
    match detect(&data)? {
        ContainerKind::MacBinary => {
            let inner = unwrap_macbinary(&data)?.to_vec();
            let kind = detect(&inner)?;
            Ok(Container { kind, data: inner })
        }
        kind => Ok(Container { kind, data }),
    }
}

fn read_limited(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_INPUT_BYTES {
        return Err(Error::Unsupported(format!(
            "{} is larger than {MAX_INPUT_BYTES} bytes",
            path.display()
        )));
    }
    Ok(fs::read(path)?)
}

/// The first regular file in `Contents/MacOS`, by name.
///
/// A bundle from an untrusted source must not make us read files outside it:
/// `Contents` and `Contents/MacOS` must be real directories (not symlinks),
/// the executable must be a regular file (not a symlink), and its canonical
/// path must lie inside the canonical bundle root. (The bundle path itself may
/// be a symlink the user chose.) A file swapped between this check and the
/// read is not defended against; this is a local tool reading local files.
fn bundle_executable(app: &Path) -> Result<std::path::PathBuf> {
    let refuse = |why: &str| Error::Unsupported(format!("{}: {why}", app.display()));
    let root = app.canonicalize()?;
    let contents = root.join("Contents");
    let macos = contents.join("MacOS");
    for dir in [&contents, &macos] {
        let m = fs::symlink_metadata(dir).map_err(|_| refuse("no Contents/MacOS"))?;
        if !m.file_type().is_dir() {
            return Err(refuse("Contents or Contents/MacOS is not a real directory"));
        }
    }
    let mut entries: Vec<_> = fs::read_dir(&macos)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    let exe = entries
        .into_iter()
        .map(|e| e.path())
        .find(|p| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()))
        .ok_or_else(|| refuse("no regular executable in Contents/MacOS"))?;
    if !exe.canonicalize()?.starts_with(&root) {
        return Err(refuse("executable resolves outside the bundle"));
    }
    Ok(exe)
}

/// The movies to process in a container: a standalone file is exactly one
/// movie (offset 0), even if its media data happens to contain bytes that
/// look like another movie header; projectors yield every embedded movie.
pub fn movies(c: &Container) -> Vec<Embedded> {
    let all = find_embedded(&c.data);
    if c.kind == ContainerKind::Standalone {
        all.into_iter().filter(|e| e.offset == 0).take(1).collect()
    } else {
        all
    }
}

/// Every embedded movie or cast, in file order (a raw scan; see [`movies`]).
pub fn find_embedded(data: &[u8]) -> Vec<Embedded> {
    (0..data.len().saturating_sub(11))
        .filter(|&i| data[i] == b'R' || data[i] == b'X')
        .filter_map(|i| {
            form_at(data, i).map(|(endian, kind)| Embedded {
                offset: i,
                endian,
                kind,
            })
        })
        .collect()
}

fn read_u32(data: &[u8], at: usize, endian: Endian, what: &'static str) -> Result<u32> {
    let b: [u8; 4] = slice(data, at, 4, what)?
        .try_into()
        .map_err(|_| Error::Malformed(what.into()))?;
    Ok(match endian {
        Endian::Big => u32::from_be_bytes(b),
        Endian::Little => u32::from_le_bytes(b),
    })
}

fn tag(name: &[u8; 4], endian: Endian) -> [u8; 4] {
    match endian {
        Endian::Big => *name,
        Endian::Little => [name[3], name[2], name[1], name[0]],
    }
}

/// Produce a self-contained movie or cast file for one embedded entry.
pub fn extract(data: &[u8], e: &Embedded) -> Result<Vec<u8>> {
    let size = read_u32(data, e.offset + 4, e.endian, "RIFX size")? as usize;
    if matches!(
        e.kind,
        EmbeddedKind::ShockwaveMovie | EmbeddedKind::ShockwaveCast
    ) {
        return Ok(slice(data, e.offset, size.saturating_add(8), "Shockwave movie")?.to_vec());
    }
    let imap = e.offset + 12;
    slice(data, e.offset, 32, "movie header and imap")?;
    if data[imap..imap + 4] != tag(b"imap", e.endian) {
        return Err(Error::Malformed(format!(
            "no imap after movie header at {}",
            e.offset
        )));
    }
    let mmap = read_u32(data, imap + 12, e.endian, "imap mmap offset")? as usize;
    match data.get(mmap..mmap.saturating_add(4)) {
        Some(t) if t == tag(b"mmap", e.endian) => {}
        Some(_) => {
            return Err(Error::Malformed(format!(
                "imap of movie at {} points at {mmap}, which is not an mmap",
                e.offset
            )));
        }
        None => {
            return Err(Error::Malformed(format!(
                "imap of movie at {} points past the end ({mmap})",
                e.offset
            )));
        }
    }
    if e.offset == 0 {
        return Ok(data.to_vec());
    }
    let total = u32::try_from(data.len() - 8)
        .map_err(|_| Error::Unsupported("container larger than 4 GiB".into()))?;
    let form = match e.kind {
        EmbeddedKind::Cast => b"MC95",
        _ => b"MV93",
    };
    let put = |v: u32| match e.endian {
        Endian::Big => v.to_be_bytes(),
        Endian::Little => v.to_le_bytes(),
    };
    let mut out = data.to_vec();
    let mut hdr = Vec::with_capacity(32);
    hdr.extend_from_slice(&tag(b"RIFX", e.endian));
    hdr.extend_from_slice(&put(total));
    hdr.extend_from_slice(&tag(form, e.endian));
    hdr.extend_from_slice(&tag(b"imap", e.endian));
    for v in [24, 1, mmap as u32, 1923] {
        hdr.extend_from_slice(&put(v));
    }
    out[..32].copy_from_slice(&hdr);
    Ok(out)
}

/// MacBinary II/III: byte 0 and 74 are zero, name length 1-63, valid CRC-16/XMODEM over bytes 0-123.
fn is_macbinary(data: &[u8]) -> bool {
    let Some(h) = data.get(..128) else {
        return false;
    };
    h[0] == 0
        && (1..=63).contains(&h[1])
        && h[74] == 0
        && h[82] == 0
        && crc16_xmodem(&h[..124]) == u16::from_be_bytes([h[124], h[125]])
}

/// Return the data fork of a MacBinary II/III file.
pub fn unwrap_macbinary(data: &[u8]) -> Result<&[u8]> {
    if !is_macbinary(data) {
        return Err(Error::Unsupported("not a MacBinary II/III file".into()));
    }
    let len = u32::from_be_bytes([data[83], data[84], data[85], data[86]]) as usize;
    slice(data, 128, len, "MacBinary data fork")
}

fn crc16_xmodem(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |mut crc, &b| {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
        crc
    })
}
