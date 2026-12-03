#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Legacy disc formats: raw 2352-byte CD images (.bin), CUE sheets and
//! Disk Copy 4.2 images. Converted in pure Rust into temporary images that
//! are mounted read-only; the temporary files and the mounts are gone once
//! the source is dropped, also after errors. These are untrusted files, so
//! truncated, lying and hostile inputs are tested as well.

use revival_core::disc::{self, DiscKind};
use revival_core::legacy::{self, TrackMode};
use revival_core::pipeline::{Source, open_source};
use std::path::{Path, PathBuf};
use std::process::Command;

const RAW: usize = 2352;
const COOKED: usize = 2048;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "revival-legacy-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

/// One raw sector around 2048 bytes of user data: sync, header (MSF, mode),
/// then mode 1 (data, EDC, zeros, ECC) or mode 2 form 1 (subheader, data,
/// EDC, ECC). EDC/ECC are left zero: readers of the user data ignore them.
fn raw_sector(lba: usize, mode: u8, data: &[u8]) -> Vec<u8> {
    assert_eq!(data.len(), COOKED);
    let mut s = vec![0u8; RAW];
    s[1..11].fill(0xFF);
    let frames = lba + 150;
    let bcd = |v: usize| (((v / 10) << 4) | (v % 10)) as u8;
    s[12] = bcd(frames / (60 * 75));
    s[13] = bcd(frames / 75 % 60);
    s[14] = bcd(frames % 75);
    s[15] = mode;
    let off = if mode == 2 { 24 } else { 16 };
    s[off..off + COOKED].copy_from_slice(data);
    s
}

/// `n` cooked sectors: sector k is filled with byte k, except sector 16,
/// which holds a primary volume descriptor signature.
fn cooked_sectors(n: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|k| {
            let mut d = vec![k as u8; COOKED];
            if k == 16 {
                d[..6].copy_from_slice(b"\x01CD001");
            }
            d
        })
        .collect()
}

fn raw_image(sectors: &[Vec<u8>], mode: u8) -> Vec<u8> {
    sectors
        .iter()
        .enumerate()
        .flat_map(|(i, d)| raw_sector(i, mode, d))
        .collect()
}

/// Tests that create temporary images run one at a time, so another
/// test's folders are never mistaken for leftovers.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Mount points of ours that hdiutil still lists.
fn still_mounted(points: &[PathBuf]) -> usize {
    let out = Command::new("/usr/bin/hdiutil")
        .arg("info")
        .output()
        .unwrap();
    let info = String::from_utf8_lossy(&out.stdout);
    points
        .iter()
        .filter(|p| info.contains(&*p.to_string_lossy()))
        .count()
}

/// Images of ours (converted in a `revival-cd-` or `revival-dc42-` folder
/// of this process) that hdiutil still has attached, mounted or not.
fn attached_images() -> Vec<String> {
    let out = Command::new("/usr/bin/hdiutil")
        .arg("info")
        .output()
        .unwrap();
    let pid = format!("-{}-", std::process::id());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| {
            l.starts_with("image-path")
                && (l.contains("revival-cd-") || l.contains("revival-dc42-"))
                && l.contains(&pid)
        })
        .map(str::to_owned)
        .collect()
}

fn listing(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect()
}

// ---------- BIN to ISO ----------

#[test]
fn mode_1_and_mode_2_raw_sectors_become_cooked_iso_sectors() {
    let dir = tmp("conv");
    let sectors = cooked_sectors(20);
    let want: Vec<u8> = sectors.concat();
    for mode in [1u8, 2] {
        let bin = write(&dir, &format!("m{mode}.bin"), &raw_image(&sectors, mode));
        assert_eq!(disc::detect(&bin).unwrap(), DiscKind::RawCd);
        let iso = dir.join(format!("m{mode}.iso"));
        let n = legacy::bin_to_iso(&bin, &iso).unwrap();
        assert_eq!(n, want.len() as u64);
        assert_eq!(std::fs::read(&iso).unwrap(), want, "mode {mode}");
    }
}

#[test]
fn a_raw_image_without_sync_is_read_by_where_its_descriptor_sits() {
    // the older detection fixture: no sync, mode byte 0, CD001 at +25
    let dir = tmp("nosync");
    let mut bin = vec![0u8; 18 * RAW];
    bin[16 * RAW + 25..16 * RAW + 30].copy_from_slice(b"CD001");
    let src = write(&dir, "x.bin", &bin);
    let iso = dir.join("x.iso");
    assert_eq!(legacy::bin_to_iso(&src, &iso).unwrap(), 18 * COOKED as u64);
    let out = std::fs::read(&iso).unwrap();
    assert_eq!(&out[16 * COOKED + 1..16 * COOKED + 6], b"CD001");
}

#[test]
fn a_trailing_partial_sector_is_ignored() {
    let dir = tmp("partial");
    let mut bin = raw_image(&cooked_sectors(18), 1);
    bin.extend_from_slice(&[0xAA; 100]);
    let src = write(&dir, "p.bin", &bin);
    let iso = dir.join("p.iso");
    assert_eq!(legacy::bin_to_iso(&src, &iso).unwrap(), 18 * COOKED as u64);
}

#[test]
fn broken_raw_images_are_refused_without_panicking() {
    let dir = tmp("badbin");
    let good = raw_image(&cooked_sectors(18), 1);
    // truncated before the volume descriptor ends
    let cut = write(&dir, "cut.bin", &good[..16 * RAW + 40]);
    assert!(legacy::bin_to_iso(&cut, &dir.join("cut.iso")).is_err());
    // empty
    let empty = write(&dir, "empty.bin", b"");
    assert!(legacy::bin_to_iso(&empty, &dir.join("empty.iso")).is_err());
    // a sync pattern with mode 3 and no descriptor
    let mut bad = good.clone();
    bad[16 * RAW + 15] = 3;
    bad[16 * RAW + 16..16 * RAW + 40].fill(0);
    let bad = write(&dir, "mode3.bin", &bad);
    assert!(legacy::bin_to_iso(&bad, &dir.join("mode3.iso")).is_err());
    // a mode byte that contradicts where the descriptor sits
    let mut liar = good.clone();
    liar[16 * RAW + 15] = 2;
    let liar = write(&dir, "liar.bin", &liar);
    assert!(legacy::bin_to_iso(&liar, &dir.join("liar.iso")).is_err());
    // nothing half-written is left behind
    for name in ["cut.iso", "empty.iso", "mode3.iso", "liar.iso"] {
        assert!(!dir.join(name).exists(), "{name}");
    }
    // an existing destination is never overwritten
    let ok = write(&dir, "ok.bin", &good);
    let keep = write(&dir, "keep.iso", b"keep");
    assert!(legacy::bin_to_iso(&ok, &keep).is_err());
    assert_eq!(std::fs::read(&keep).unwrap(), b"keep");
}

#[test]
fn an_absurdly_large_raw_image_is_refused_before_converting() {
    let dir = tmp("huge");
    let p = dir.join("huge.bin");
    std::fs::write(&p, raw_image(&cooked_sectors(18), 1)).unwrap();
    // sparse: costs no disk space
    std::fs::OpenOptions::new()
        .write(true)
        .open(&p)
        .unwrap()
        .set_len(6 * 1024 * 1024 * 1024)
        .unwrap();
    let start = std::time::Instant::now();
    let e = legacy::bin_to_iso(&p, &dir.join("huge.iso")).unwrap_err();
    assert!(start.elapsed().as_secs() < 5, "refused quickly");
    assert!(e.to_string().contains("too large"), "{e}");
    assert!(!dir.join("huge.iso").exists());
}

// ---------- CUE ----------

#[test]
fn a_cue_sheet_is_parsed_into_tracks() {
    let cue = legacy::parse_cue(
        "REM made by hand\r\nCATALOG 0000000000000\r\n\
         FILE \"My Disc.bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\n\
         \x20 TRACK 02 AUDIO\r\n    PREGAP 00:02:00\r\n    INDEX 00 10:00:00\r\n    INDEX 01 10:02:00\r\n\
         FILE plain.bin BINARY\n  TRACK 03 MODE1/2048\n    INDEX 01 00:00:00\n",
    )
    .unwrap();
    assert_eq!(cue.tracks.len(), 3);
    assert_eq!(cue.tracks[0].file, "My Disc.bin");
    assert_eq!(cue.tracks[0].mode, TrackMode::Mode2Raw);
    assert_eq!(cue.tracks[1].mode, TrackMode::Audio);
    assert_eq!(cue.tracks[1].index0, Some(10 * 60 * 75));
    assert_eq!(cue.tracks[1].index1, 10 * 60 * 75 + 150);
    assert_eq!(cue.tracks[2].file, "plain.bin");
    assert_eq!(cue.tracks[2].mode, TrackMode::Mode1Cooked);
}

#[test]
fn malformed_cue_sheets_are_refused() {
    for text in [
        "",
        "TRACK 01 MODE1/2352\nINDEX 01 00:00:00\n", // no FILE
        "FILE \"a.bin\" BINARY\n",                  // no TRACK
        "FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\n", // no INDEX 01
        "FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:75\n", // frame 75
        "FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 99999999999:00:00\n",
        "FILE \"a.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n", // open quote
        "\u{0}\u{1}\u{2}binary junk",
    ] {
        assert!(legacy::parse_cue(text).is_err(), "{text:?}");
    }
}

/// A cue sheet next to a raw mode 1 image of a real ISO, made in the test.
fn cue_fixture(tag: &str, file_line: &str) -> (PathBuf, PathBuf) {
    let dir = tmp(tag);
    let bin = write(&dir, "disc.bin", &raw_image(&cooked_sectors(18), 1));
    let cue = write(
        &dir,
        "disc.cue",
        format!("{file_line}\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n").as_bytes(),
    );
    (cue, bin)
}

#[test]
fn a_cue_finds_its_bin_in_its_own_folder_only() {
    let (cue, bin) = cue_fixture("cueok", "FILE \"disc.bin\" BINARY");
    assert_eq!(disc::detect(&cue).unwrap(), DiscKind::Cue);
    let track = legacy::cue_data_track(&cue).unwrap();
    assert_eq!(track.bin, bin);
    assert_eq!(track.mode, TrackMode::Mode1Raw);
    // the same bin named in other ways is refused
    let outside = tmp("cue-outside");
    write(&outside, "x.bin", &raw_image(&cooked_sectors(18), 1));
    let up = format!(
        "FILE \"../{}/x.bin\" BINARY",
        outside.file_name().unwrap().to_string_lossy()
    );
    let abs = format!("FILE \"{}\" BINARY", outside.join("x.bin").display());
    for line in [
        up.as_str(),
        abs.as_str(),
        "FILE \"sub/disc.bin\" BINARY",
        "FILE \"..\\disc.bin\" BINARY",
        "FILE \"..\" BINARY",
        "FILE \".\" BINARY",
        "FILE \"\" BINARY",
    ] {
        let (cue, _) = cue_fixture("cuebad", line);
        let e = legacy::cue_data_track(&cue);
        assert!(e.is_err(), "{line} was accepted");
    }
}

#[test]
fn a_cue_whose_bin_is_missing_or_a_link_out_is_refused() {
    let _serial = serial();
    let (cue, bin) = cue_fixture("cuemissing", "FILE \"disc.bin\" BINARY");
    std::fs::remove_file(&bin).unwrap();
    let e = legacy::cue_data_track(&cue).unwrap_err().to_string();
    assert!(e.contains("disc.bin"), "{e}");
    let before = temp_entries("revival-cd-");
    assert!(open_source(&cue).is_err());
    assert!(temp_entries("revival-cd-").is_subset(&before));
    assert_eq!(attached_images(), Vec::<String>::new(), "nothing attached");
    // a symlink in the cue's folder that points elsewhere
    let outside = tmp("cue-target");
    let target = write(&outside, "t.bin", &raw_image(&cooked_sectors(18), 1));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &bin).unwrap();
    assert!(legacy::cue_data_track(&cue).is_err());
}

#[test]
fn a_cue_uses_its_first_data_track_and_ignores_audio() {
    let dir = tmp("cueaudio");
    // audio first (2 seconds = 150 sectors of silence), then the data track
    let mut bin = vec![0u8; 150 * RAW];
    bin.extend(raw_image(&cooked_sectors(18), 2));
    write(&dir, "mixed.bin", &bin);
    let cue = write(
        &dir,
        "mixed.cue",
        b"FILE \"mixed.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n\
          TRACK 02 MODE2/2352\nINDEX 01 00:02:00\n",
    );
    let track = legacy::cue_data_track(&cue).unwrap();
    assert_eq!(track.mode, TrackMode::Mode2Raw);
    assert_eq!(track.start, 150 * RAW as u64);
    let iso = dir.join("mixed.iso");
    legacy::convert_track(&track, &iso).unwrap();
    assert_eq!(std::fs::read(&iso).unwrap(), cooked_sectors(18).concat());
    // only audio: nothing to read
    let audio = write(
        &dir,
        "audio.cue",
        b"FILE \"mixed.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    );
    let e = legacy::cue_data_track(&audio).unwrap_err().to_string();
    assert!(e.contains("data track"), "{e}");
}

// ---------- real images through open_source ----------

/// A cooked ISO 9660 image of a folder holding a movie and a text file.
fn iso_image(tag: &str) -> Option<Vec<u8>> {
    let src = tmp(&format!("{tag}-src"));
    std::fs::write(src.join("note.txt"), b"linked data").unwrap();
    std::fs::write(src.join("Movie.dir"), b"XFIR\0\0\0\0MV93").unwrap();
    let img = tmp(&format!("{tag}-img")).join("disc.iso");
    let ok = Command::new("/usr/bin/hdiutil")
        .args([
            "makehybrid",
            "-quiet",
            "-iso",
            "-joliet",
            "-default-volume-name",
            "RAWDISC",
            "-o",
        ])
        .arg(&img)
        .arg(&src)
        .status()
        .ok()?
        .success();
    if !ok {
        eprintln!("SKIP: hdiutil makehybrid failed");
        return None;
    }
    Some(std::fs::read(&img).unwrap())
}

fn to_raw(iso: &[u8], mode: u8) -> Vec<u8> {
    let sectors: Vec<Vec<u8>> = iso.chunks(COOKED).map(<[u8]>::to_vec).collect();
    raw_image(&sectors, mode)
}

/// Open `path`, check the mounted volume holds the note, then drop it and
/// check that the mount and the temporary image are gone.
fn open_mount_and_clean_up(path: &Path) {
    let (points, scratch);
    {
        let src = open_source(path).unwrap();
        let Source::Disc { mounted, .. } = &src else {
            panic!("expected a disc for {}", path.display())
        };
        points = mounted.points().to_vec();
        scratch = src.scratch().map(Path::to_path_buf).unwrap();
        assert!(scratch.is_dir(), "the converted image exists while mounted");
        let names = listing(mounted.best().unwrap());
        assert!(names.iter().any(|n| n.starts_with("note.txt")), "{names:?}");
        assert_eq!(still_mounted(&points), points.len());
    }
    assert_eq!(still_mounted(&points), 0, "detached when dropped");
    assert_eq!(attached_images(), Vec::<String>::new(), "image detached");
    assert!(!scratch.exists(), "temporary image removed");
}

#[test]
fn a_real_raw_bin_and_its_cue_mount_and_clean_up() {
    let _serial = serial();
    let Some(iso) = iso_image("realbin") else {
        return;
    };
    let dir = tmp("realbin");
    for mode in [1u8, 2] {
        let bin = write(&dir, &format!("Work{mode}.bin"), &to_raw(&iso, mode));
        open_mount_and_clean_up(&bin);
        let cue = write(
            &dir,
            &format!("Work{mode}.cue"),
            format!(
                "FILE \"Work{mode}.bin\" BINARY\n  TRACK 01 MODE{mode}/2352\n    INDEX 01 00:00:00\n"
            )
            .as_bytes(),
        );
        open_mount_and_clean_up(&cue);
    }
    // a cooked track named by a cue
    write(&dir, "Cooked.img", &iso);
    let cue = write(
        &dir,
        "Cooked.cue",
        b"FILE \"Cooked.img\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    );
    open_mount_and_clean_up(&cue);
}

#[test]
fn a_bin_that_will_not_mount_leaves_no_temporary_image() {
    let _serial = serial();
    let dir = tmp("nomount");
    // converts fine, but the volume descriptor is all there is
    let bin = write(&dir, "junk.bin", &raw_image(&cooked_sectors(18), 1));
    let before = temp_entries("revival-cd-");
    assert!(open_source(&bin).is_err());
    let after = temp_entries("revival-cd-");
    assert!(after.is_subset(&before), "left behind: {after:?}");
    assert_eq!(attached_images(), Vec::<String>::new(), "nothing attached");
}

/// Our temporary folders with `prefix`, by name.
fn temp_entries(prefix: &str) -> std::collections::BTreeSet<String> {
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(prefix) && n.contains(&format!("-{}-", std::process::id())))
        .collect()
}

// ---------- Disk Copy 4.2 ----------

fn dc42(name: &[u8], data: &[u8], tags: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 0x54];
    h[0] = name.len() as u8;
    h[1..1 + name.len()].copy_from_slice(name);
    h[0x40..0x44].copy_from_slice(&(data.len() as u32).to_be_bytes());
    h[0x44..0x48].copy_from_slice(&(tags.len() as u32).to_be_bytes());
    h[0x50] = 1; // 800K
    h[0x51] = 0x22;
    h[0x52] = 0x01;
    h[0x53] = 0x00;
    h.extend_from_slice(data);
    h.extend_from_slice(tags);
    h
}

#[test]
fn a_disk_copy_header_is_parsed_and_its_data_extracted() {
    let dir = tmp("dc42");
    let data: Vec<u8> = (0..2048u32).map(|i| (i % 251) as u8).collect();
    let tags = vec![7u8; 4 * 12];
    let img = write(&dir, "Disk.image", &dc42(b"My Disk", &data, &tags));
    assert_eq!(disc::detect(&img).unwrap(), DiscKind::DiskCopy42);
    let bytes = std::fs::read(&img).unwrap();
    let h = legacy::parse_dc42(&bytes[..0x54], bytes.len() as u64).unwrap();
    assert_eq!(h.name, "My Disk");
    assert_eq!((h.data_size, h.tag_size), (2048, 48));
    let raw = dir.join("disk.raw");
    legacy::dc42_to_raw(&img, &raw).unwrap();
    assert_eq!(std::fs::read(&raw).unwrap(), data);
}

#[test]
fn lying_disk_copy_headers_are_refused() {
    let dir = tmp("dc42bad");
    let data = vec![0u8; 1024];
    let good = dc42(b"X", &data, &[]);
    // data size past the end of the file
    let mut past = good.clone();
    past[0x40..0x44].copy_from_slice(&(1024u32 * 1024).to_be_bytes());
    // data size not a whole number of blocks
    let mut odd = good.clone();
    odd[0x40..0x44].copy_from_slice(&1000u32.to_be_bytes());
    // tags past the end
    let mut tags = good.clone();
    tags[0x44..0x48].copy_from_slice(&u32::MAX.to_be_bytes());
    // name length of zero / over 63
    let mut noname = good.clone();
    noname[0] = 0;
    let mut longname = good.clone();
    longname[0] = 64;
    for (label, bytes) in [
        ("past", past),
        ("odd", odd),
        ("tags", tags),
        ("noname", noname),
        ("longname", longname),
        ("short", good[..0x40].to_vec()),
    ] {
        let p = write(&dir, label, &bytes);
        if bytes.len() >= 0x54 {
            assert!(
                legacy::parse_dc42(&bytes[..0x54], bytes.len() as u64).is_err(),
                "{label}"
            );
        }
        assert!(legacy::dc42_to_raw(&p, &dir.join(format!("{label}.raw"))).is_err());
        assert!(!dir.join(format!("{label}.raw")).exists(), "{label}");
        assert_ne!(disc::detect(&p).unwrap(), DiscKind::DiskCopy42, "{label}");
    }
}

#[test]
fn a_400k_mfs_disk_is_explained_not_mounted() {
    let _serial = serial();
    let dir = tmp("mfs");
    let mut data = vec![0u8; 400 * 1024];
    data[1024] = 0xD2;
    data[1025] = 0xD7;
    let img = write(&dir, "System 1.image", &dc42(b"System 1", &data, &[]));
    let before = temp_entries("revival-dc42-");
    let e = open_source(&img).unwrap_err().to_string();
    assert!(e.contains("MFS"), "{e}");
    assert!(temp_entries("revival-dc42-").is_subset(&before));
    assert_eq!(attached_images(), Vec::<String>::new(), "nothing attached");
}

#[test]
fn a_real_disk_copy_image_mounts_lists_and_cleans_up() {
    let _serial = serial();
    let dir = tmp("dc42real");
    let src = dir.join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("note.txt"), b"hello").unwrap();
    let ok = Command::new("/usr/bin/hdiutil")
        .args([
            "create",
            "-quiet",
            "-size",
            "2m",
            "-fs",
            "HFS+",
            "-layout",
            "NONE",
            "-format",
            "UDTO",
            "-volname",
            "Floppy",
            "-srcfolder",
        ])
        .arg(&src)
        .arg("-o")
        .arg(dir.join("raw"))
        .status()
        .unwrap()
        .success();
    if !ok {
        eprintln!("SKIP: hdiutil create failed");
        return;
    }
    let raw = std::fs::read(dir.join("raw.cdr")).unwrap();
    let img = write(&dir, "Floppy.image", &dc42(b"Floppy", &raw, &[]));
    assert_eq!(disc::detect(&img).unwrap(), DiscKind::DiskCopy42);
    open_mount_and_clean_up(&img);
    // the same HFS+ volume as a raw Mac-only CD: sync and mode, no CD001
    let bin = write(&dir, "MacOnly.bin", &to_raw(&raw, 1));
    assert_eq!(disc::detect(&bin).unwrap(), DiscKind::RawCd);
    open_mount_and_clean_up(&bin);
}
