#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Exporting a movie's members to files plus a manifest.

mod common;

use revival_core::container::{extract, find_embedded};
use revival_core::export::{self, Options};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("revival-export-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn vigilance() -> Option<Vec<u8>> {
    let raw = std::fs::read(common::require_sample("Vigilance 1.0.app")?).unwrap();
    let e = find_embedded(&raw)[0];
    Some(extract(&raw, &e).unwrap())
}

fn files_by_ext(root: &Path) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let real = p.canonicalize().unwrap();
                assert!(
                    real.starts_with(root.canonicalize().unwrap()),
                    "{} escapes the output",
                    p.display()
                );
                *out.entry(p.extension().unwrap().to_string_lossy().into_owned())
                    .or_default() += 1;
            }
        }
    }
    out
}

fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let dec = png::Decoder::new(std::fs::File::open(path).unwrap());
    let mut r = dec.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    let rgb: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => buf,
        png::ColorType::Rgba => buf.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g]).collect(),
        other => panic!("{}: unexpected PNG colour type {other:?}", path.display()),
    };
    (info.width, info.height, rgb)
}

#[test]
fn vigilance_exports_every_member_with_a_manifest() {
    let Some(data) = vigilance() else { return };
    let out = tempdir("vigilance");
    let report = export::export_movie(&data, &out, &Options::default()).unwrap();
    assert_eq!(
        report.failed,
        0,
        "{:?}",
        report
            .rows
            .iter()
            .filter(|r| r.status == "failed")
            .take(5)
            .collect::<Vec<_>>()
    );
    let counts = files_by_ext(&out);
    assert_eq!(counts.get("png"), Some(&3468));
    assert_eq!(
        counts.get("txt"),
        Some(&155),
        "153 fields + 2 button labels"
    );
    assert_eq!(counts.get("wav"), Some(&2));
    assert_eq!(counts.get("act"), Some(&1));
    assert_eq!(counts.get("csv"), Some(&1));
    let manifest = std::fs::read_to_string(out.join("manifest.csv")).unwrap();
    assert_eq!(
        manifest.lines().count(),
        1 + 3682,
        "header + one row per member"
    );
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn export_never_overwrites_existing_files() {
    let Some(data) = vigilance() else { return };
    let out = tempdir("again");
    export::export_movie(&data, &out, &Options::default()).unwrap();
    let probe = out.join("text/Internal/0001.txt");
    std::fs::write(&probe, "user edit").unwrap();
    let second = export::export_movie(&data, &out, &Options::default());
    assert!(second.is_err() || second.as_ref().unwrap().failed > 0);
    assert_eq!(std::fs::read_to_string(&probe).unwrap(), "user edit");
    std::fs::remove_dir_all(&out).unwrap();
}

/// Cross-check against the Python prototype's export (samples/vigilance-export),
/// whose output was inspected visually: same pixels, same text, same WAV bytes.
#[test]
fn vigilance_export_matches_the_prototype_export() {
    // optional: the user removed this one-off prototype export (2026-12-03),
    // so it is compared when present but never required
    let Some(proto) = common::find_sample("vigilance-export/media", &common::sample_dirs()) else {
        eprintln!(
            "SKIP: optional sample \"vigilance-export/media\" (prototype export) not present"
        );
        return;
    };
    let Some(data) = vigilance() else { return };
    let out = tempdir("crosscheck");
    let report = export::export_movie(&data, &out, &Options::default()).unwrap();
    let ours: BTreeMap<(String, u32), String> = report
        .rows
        .iter()
        .filter_map(|r| Some(((r.library.clone(), r.member), r.file.clone()?)))
        .collect();
    let manifest = std::fs::read_to_string(proto.join("manifest.csv")).unwrap();
    let (mut png_n, mut txt_n, mut wav_n) = (0, 0, 0);
    for line in manifest.lines().skip(1) {
        let cols: Vec<&str> = line.splitn(6, ',').collect();
        let (lib, num, kind, file) = (cols[0], cols[1].parse::<u32>().unwrap(), cols[2], cols[4]);
        if file.is_empty() {
            continue;
        }
        let mine = out.join(
            ours.get(&(lib.to_owned(), num))
                .unwrap_or_else(|| panic!("{lib} #{num} not exported")),
        );
        let theirs = proto.join(file);
        match kind {
            "bitmap" => {
                assert_eq!(read_png(&mine), read_png(&theirs), "{lib} #{num}");
                png_n += 1;
            }
            "field" => {
                assert_eq!(
                    std::fs::read_to_string(&mine).unwrap(),
                    std::fs::read_to_string(&theirs).unwrap(),
                    "{lib} #{num}"
                );
                txt_n += 1;
            }
            "sound" => {
                assert_eq!(
                    std::fs::read(&mine).unwrap(),
                    std::fs::read(&theirs).unwrap(),
                    "{lib} #{num}"
                );
                wav_n += 1;
            }
            _ => {}
        }
    }
    eprintln!("cross-checked {png_n} bitmaps, {txt_n} texts, {wav_n} sounds");
    assert_eq!((png_n, txt_n, wav_n), (3468, 153, 2));
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn linked_bitmaps_are_reported_not_failed() {
    let Some(p) = common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with("tonguetwister/test/data/images.dir"))
    else {
        return;
    };
    let data = std::fs::read(p).unwrap();
    let out = tempdir("linked");
    let report = export::export_movie(&data, &out, &Options::default()).unwrap();
    assert_eq!(report.failed, 0);
    let linked: Vec<u32> = report
        .rows
        .iter()
        .filter(|r| {
            r.status == "unsupported" && r.note.contains("linked external file: C:\\My Documents\\")
        })
        .map(|r| r.member)
        .collect();
    assert_eq!(
        linked,
        [9, 10, 11, 12, 32],
        "linked per images.txt, with their original paths"
    );
    let empty: Vec<u32> = report
        .rows
        .iter()
        .filter(|r| r.status == "skipped" && r.note.contains("empty"))
        .map(|r| r.member)
        .collect();
    assert_eq!(empty, [22, 41, 42, 43, 44, 45, 46], "0x0 bitmaps");
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn csv_fields_are_escaped_and_formula_safe() {
    assert_eq!(export::csv_field("plain"), "plain");
    assert_eq!(export::csv_field("a,b"), "\"a,b\"");
    assert_eq!(export::csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(export::csv_field("two\nlines"), "\"two\nlines\"");
    for hostile in ["=HYPERLINK(\"x\")", "+1", "-1+2", "@SUM(A1)", "\tx"] {
        let f = export::csv_field(hostile);
        let inner = f.trim_start_matches('"');
        assert!(
            inner.starts_with('\''),
            "{hostile:?} -> {f:?} must not start a formula"
        );
    }
}

#[test]
fn director_4_bitmaps_and_labels_are_exported() {
    let Some(p) = common::corpus_files()
        .into_iter()
        .find(|p| p.ends_with("director-tests/saving/bitmap_d4_mac.dir"))
    else {
        return;
    };
    let data = std::fs::read(p).unwrap();
    let out = tempdir("d4");
    let report = export::export_movie(&data, &out, &Options::default()).unwrap();
    let status: Vec<(u32, &str, &str)> = report
        .rows
        .iter()
        .map(|r| (r.member, r.kind.as_str(), r.status))
        .collect();
    assert_eq!(
        status,
        [
            (1, "bitmap", "exported"),
            (2, "button", "exported"),
            (3, "button", "exported"),
            (4, "bitmap", "exported"),
            (5, "script", "skipped")
        ]
    );
    let mut texts: Vec<String> = report
        .rows
        .iter()
        .filter(|r| r.kind == "button")
        .map(|r| std::fs::read_to_string(out.join(r.file.as_ref().unwrap())).unwrap())
        .collect();
    texts.sort();
    assert_eq!(texts, ["Duplicate Bitmap", "Save Movie"]);
    std::fs::remove_dir_all(&out).unwrap();
}
