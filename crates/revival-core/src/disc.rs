//! CD-ROM and disk images. Director works were often published on hybrid
//! CDs (ISO 9660 for Windows, HFS for the Mac). An image is recognised by
//! its content, mounted read-only and hidden with macOS's hdiutil into a
//! fresh folder, and always detached again when [`Mounted`] is dropped.
//! Older formats (raw `.bin`/`.cue` CD images, Disk Copy 4.2 floppies) are
//! recognised here and converted by [`crate::legacy`]; archives (StuffIt,
//! BinHex, Compact Pro, zip) are recognised here and expanded by
//! [`crate::archive`]. A Toast burn project is explained instead.

use crate::error::{Error, Result};
use crate::legacy;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HDIUTIL: &str = "/usr/bin/hdiutil";
const MOUNT_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscKind {
    /// ISO 9660, HFS/HFS+, an Apple partition map or a UDIF `.dmg`.
    Image,
    /// Raw 2352-byte CD sectors (`.bin`).
    RawCd,
    /// A CUE sheet naming a `.bin` next to it.
    Cue,
    /// A Disk Copy 4.2 floppy image.
    DiskCopy42,
    /// An archive `unar` expands, with its format's name ("StuffIt").
    Archive(String),
    /// A Roxio Toast burn project: a list of files to burn, not their data.
    ToastProject,
    /// Recognised but not readable here, with the reason.
    Unsupported(String),
    NotADisc,
}

/// What to tell someone who dropped a file of this kind.
pub fn explain(kind: &DiscKind) -> String {
    match kind {
        DiscKind::Image => "a disc image".into(),
        DiscKind::RawCd => "a raw CD image (.bin)".into(),
        DiscKind::Cue => "a CUE sheet".into(),
        DiscKind::DiskCopy42 => "a Disk Copy 4.2 image".into(),
        DiscKind::Archive(format) => format!(
            "This is a {format} archive. Expanding it needs the command line tool of The \
             Unarchiver: it comes with the app; for the command line tool, run scripts/build_media_tools.sh or \
             install it with Homebrew (brew install unar). Or expand the archive \
             yourself and use what it contains."
        ),
        DiscKind::ToastProject => "This is a Toast burn project: it lists the files that were burned to the \
            CD but holds none of their data. Use the folder that holds those files (or the disc image) instead."
            .into(),
        DiscKind::Unsupported(why) => why.clone(),
        DiscKind::NotADisc => "not a disc image".into(),
    }
}

fn at(buf: &[u8], off: usize, magic: &[u8]) -> bool {
    buf.get(off..off + magic.len()) == Some(magic)
}

/// Recognise a disc image (or a look-alike) by its content.
pub fn detect(path: &Path) -> Result<DiscKind> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut head = Vec::new();
    (&mut f).take(64 * 1024).read_to_end(&mut head)?;
    let mut tail = [0u8; 512];
    let tail_ok = len >= 512 && {
        f.seek(SeekFrom::Start(len - 512))?;
        f.read_exact(&mut tail).is_ok()
    };
    if at(&head, 0, b"TISO") {
        return Ok(DiscKind::ToastProject);
    }
    if let Some(format) = archive_format(path, &head, len) {
        return Ok(DiscKind::Archive(format.into()));
    }
    // raw 2352-byte sectors (.bin): the volume descriptor of sector 16
    let raw = 16 * 2352;
    if at(&head, raw + 17, b"CD001") || at(&head, raw + 25, b"CD001") || legacy::looks_raw(&head) {
        return Ok(DiscKind::RawCd);
    }
    if at(&head, 16 * 2048 + 1, b"CD001")
        || at(&head, 1024, b"BD")
        || at(&head, 1024, b"H+")
        || at(&head, 1024, b"HX")
        || (at(&head, 0, b"ER") && at(&head, 512, b"PM"))
        || (tail_ok && at(&tail, 0, b"koly"))
    {
        return Ok(DiscKind::Image);
    }
    // Disk Copy 4.2: a Pascal name, sizes that fit the file, 0x0100 at 0x52
    if legacy::parse_dc42(&head, len).is_ok() {
        return Ok(DiscKind::DiskCopy42);
    }
    if legacy::looks_like_cue(&head, len) {
        return Ok(DiscKind::Cue);
    }
    Ok(DiscKind::NotADisc)
}

/// The archive format `head` (the start of the file at `path`, `len` bytes
/// long) is in, if `unar` should expand it.
fn archive_format(path: &Path, head: &[u8], len: u64) -> Option<&'static str> {
    if (at(head, 0, b"SIT!") && at(head, 10, b"rLau")) || at(head, 0, b"StuffIt (c)") {
        return Some("StuffIt");
    }
    let marker = b"(This file must be converted with BinHex";
    if head
        .get(..head.len().min(2048))
        .is_some_and(|h| h.windows(marker.len()).any(|w| w == marker))
    {
        return Some("BinHex");
    }
    if at(head, 0, b"PK\x03\x04") || at(head, 0, b"PK\x05\x06") {
        return Some("zip");
    }
    // Compact Pro has no real signature: version 1, volume 1, a directory
    // offset inside the file, and the .cpt extension
    let cpt = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cpt"));
    if cpt
        && head.len() >= 8
        && head[0] == 1
        && head[1] == 1
        && u64::from(u32::from_be_bytes([head[4], head[5], head[6], head[7]])) < len
    {
        return Some("Compact Pro");
    }
    None
}

/// One mounted volume of an image.
#[derive(Debug, Clone)]
struct Volume {
    point: PathBuf,
    /// hdiutil's `volume-kind` (hfs, cd9660, ...), lower case.
    kind: String,
}

/// A mounted image; detached when dropped.
#[derive(Debug)]
pub struct Mounted {
    volumes: Vec<Volume>,
    points: Vec<PathBuf>,
    /// The whole-disk device to detach.
    disk: String,
    /// The folder the volumes were mounted under.
    root: PathBuf,
}

impl Mounted {
    pub fn points(&self) -> &[PathBuf] {
        &self.points
    }

    /// The volume to read: the Mac (HFS) side of a hybrid disc, else the first.
    pub fn best(&self) -> Option<&Path> {
        self.volumes
            .iter()
            .find(|v| v.kind.contains("hfs"))
            .or_else(|| self.volumes.first())
            .map(|v| v.point.as_path())
    }
}

fn detach(disk: &str) {
    for force in [false, true] {
        let mut c = Command::new(HDIUTIL);
        c.arg("detach").arg(disk).arg("-quiet");
        if force {
            c.arg("-force");
        }
        if c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return;
        }
    }
}

/// Detach every image hdiutil lists with a mount point under `root`, for
/// when the whole-disk device is not known (a timeout, odd output).
fn detach_under(root: &Path) {
    let Ok(out) = Command::new(HDIUTIL)
        .args(["info", "-plist"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return;
    };
    let xml = String::from_utf8_lossy(&out.stdout);
    for e in entities(&xml) {
        let get = |k: &str| e.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        if let (Some(point), Some(dev)) = (get("mount-point"), get("dev-entry"))
            && Path::new(&point).starts_with(root)
        {
            detach(&dev);
        }
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        if self.disk.is_empty() {
            detach_under(&self.root);
        } else {
            detach(&self.disk);
        }
        // the mount folders are empty once detached; remove only those
        for p in &self.points {
            let _ = std::fs::remove_dir(p);
        }
        let _ = std::fs::remove_dir(&self.root);
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The `<key>…</key><string>…</string>` pairs of each `<dict>` in hdiutil's
/// plist output (the entities are flat dicts of strings).
fn entities(xml: &str) -> Vec<Vec<(String, String)>> {
    let mut out = Vec::new();
    for chunk in xml.split("<dict>").skip(1) {
        let body = chunk.split("</dict>").next().unwrap_or("");
        let mut pairs = Vec::new();
        let mut rest = body;
        while let Some(k0) = rest.find("<key>") {
            let after = &rest[k0 + 5..];
            let Some(k1) = after.find("</key>") else {
                break;
            };
            let key = &after[..k1];
            let val_part = after[k1 + 6..].trim_start();
            if let Some(v) = val_part.strip_prefix("<string>")
                && let Some(v1) = v.find("</string>")
            {
                pairs.push((unescape(key), unescape(&v[..v1])));
            }
            rest = &after[k1 + 6..];
        }
        out.push(pairs);
    }
    out
}

/// Mount `image` read-only, hidden from the Finder, under a fresh folder.
pub fn mount(image: &Path) -> Result<Mounted> {
    mount_as(image, false)
}

/// [`mount`] for a raw disk image (a bare copy of a disk's blocks, such as
/// the data of a Disk Copy 4.2 image), which hdiutil does not recognise by
/// itself.
pub fn mount_raw(image: &Path) -> Result<Mounted> {
    mount_as(image, true)
}

fn mount_as(image: &Path, raw: bool) -> Result<Mounted> {
    // canonical, hence absolute: it starts with '/' and can never be read
    // as one of hdiutil's options
    let image = image.canonicalize()?;
    if !image.is_absolute() || !image.is_file() {
        return Err(Error::Tool(format!(
            "{} is not a disc image file",
            image.display()
        )));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let root = std::env::temp_dir().join(format!("revival-mnt-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&root)?;
    // canonical (/var -> /private/var), as hdiutil reports mount points
    let root = root.canonicalize()?;
    let mut child = Command::new(HDIUTIL)
        .args([
            "attach",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-noautofsck",
            "-plist",
        ])
        .args(if raw {
            &["-imagekey", "diskimage-class=CRawDiskImage"][..]
        } else {
            &[][..]
        })
        .arg("-mountrandom")
        .arg(&root)
        .arg(&image)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Tool(format!("cannot run hdiutil: {e}")))?;
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = stdout.as_mut() {
            let _ = o.take(4 * 1024 * 1024).read_to_string(&mut s);
        }
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if start.elapsed() > MOUNT_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            // it may have attached before it was stopped
            detach_under(&root);
            let _ = std::fs::remove_dir(&root);
            return Err(Error::Tool(
                "hdiutil did not finish mounting the image in time".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let xml = reader.join().unwrap_or_default();
    let mut disk = String::new();
    let mut volumes = Vec::new();
    for e in entities(&xml) {
        let get = |k: &str| e.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        if let Some(dev) = get("dev-entry")
            && (disk.is_empty() || dev.len() < disk.len())
        {
            disk = dev;
        }
        if let Some(point) = get("mount-point") {
            volumes.push(Volume {
                point: PathBuf::from(point),
                kind: get("volume-kind").unwrap_or_default().to_ascii_lowercase(),
            });
        }
    }
    let points: Vec<PathBuf> = volumes.iter().map(|v| v.point.clone()).collect();
    let mounted = Mounted {
        volumes,
        points,
        disk,
        root,
    };
    if !status.success() || mounted.volumes.is_empty() {
        // Drop detaches whatever did attach
        return Err(Error::Tool(format!(
            "the image could not be mounted ({})",
            if status.success() {
                "no readable volume".to_owned()
            } else {
                status.to_string()
            }
        )));
    }
    // every mount point must be where we asked
    if !mounted.points.iter().all(|p| p.starts_with(&mounted.root)) {
        return Err(Error::Tool(
            "hdiutil mounted the image somewhere unexpected".into(),
        ));
    }
    Ok(mounted)
}
