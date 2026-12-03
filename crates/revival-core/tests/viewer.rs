#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The static viewer: index.html + viewer.js + data.js, openable from file://.

mod common;

use revival_core::container::{extract, find_embedded};
use revival_core::export::{self, Options, Report, Row};
use revival_core::viewer::{self, MovieExport};
use std::path::PathBuf;

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("revival-viewer-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn json_strings_cannot_break_out_of_a_script_and_are_ascii() {
    let j = viewer::json_string("a\"b\\c\n</script><!--\u{2028}\u{2029}é中😀\u{1}&");
    assert!(j.is_ascii(), "{j}");
    assert!(!j.contains(['<', '>', '&']), "{j}");
    for needle in [
        "\\\"",
        "\\\\",
        "\\n",
        "\\u003c/script\\u003e",
        "\\u003c!--",
        "\\u2028",
        "\\u2029",
        "\\u00e9",
        "\\u4e2d",
        "\\ud83d\\ude00",
        "\\u0001",
        "\\u0026",
    ] {
        assert!(j.contains(needle), "missing {needle} in {j}");
    }
    assert!(j.starts_with('"') && j.ends_with('"'));
}

fn hostile_report() -> Report {
    let row = |member, name: &str, file: Option<&str>| Row {
        library: "Internal</script>".into(),
        member,
        kind: "bitmap".into(),
        name: name.into(),
        file: file.map(str::to_owned),
        status: "exported",
        ..Row::default()
    };
    Report {
        rows: vec![
            row(
                1,
                "\"><img src=x onerror=alert(1)>",
                Some("bitmaps/x/0001.png"),
            ),
            row(2, "a#b", Some("bitmaps/x/0002_a#b.png")),
            row(3, "%2e%2e", None),
        ],
        exported: 2,
        ..Report::default()
    }
}

#[test]
fn hostile_names_reach_data_js_only_as_escaped_json() {
    let out = tempdir("hostile");
    std::fs::create_dir_all(out.join("lingo")).unwrap();
    std::fs::write(
        out.join("lingo/evil.ls"),
        "on x\n  put \"</script><img src=x onerror=alert(2)>\"\nend\n",
    )
    .unwrap();
    viewer::build(
        &out,
        "Test </title>",
        &[MovieExport {
            label: "m".into(),
            dir: String::new(),
            report: hostile_report(),
        }],
    )
    .unwrap();
    let data = std::fs::read_to_string(out.join("data.js")).unwrap();
    assert!(data.is_ascii());
    assert!(!data.contains(['<', '>']), "raw angle brackets in data.js");
    assert!(
        data.contains("onerror=alert(1)") && data.contains("onerror=alert(2)"),
        "content kept, escaped"
    );
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        !html.contains("onerror"),
        "index.html is static and carries no data"
    );
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn the_viewer_never_overwrites_an_existing_page() {
    let out = tempdir("overwrite");
    std::fs::write(out.join("index.html"), "keep").unwrap();
    let r = viewer::build(
        &out,
        "t",
        &[MovieExport {
            label: "m".into(),
            dir: String::new(),
            report: Report::default(),
        }],
    );
    assert!(r.is_err());
    assert_eq!(
        std::fs::read_to_string(out.join("index.html")).unwrap(),
        "keep"
    );
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn vigilance_viewer_carries_every_member_text_and_script() {
    let Some(sample) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let raw = std::fs::read(sample).unwrap();
    let movie = extract(&raw, &find_embedded(&raw)[0]).unwrap();
    let out = tempdir("vigilance");
    let report = export::export_movie(&movie, &out, &Options::default()).unwrap();
    std::fs::create_dir_all(out.join("lingo/casts")).unwrap();
    std::fs::write(out.join("lingo/casts/a.ls"), "on startMovie\nend\n").unwrap();
    viewer::build(
        &out,
        "Vigilance 1.0",
        &[MovieExport {
            label: "Vigilance".into(),
            dir: String::new(),
            report,
        }],
    )
    .unwrap();
    let data = std::fs::read_to_string(out.join("data.js")).unwrap();
    assert_eq!(
        data.matches("\"num\":").count(),
        3682,
        "one entry per member"
    );
    assert_eq!(
        data.matches("\"text\":").count(),
        155,
        "text inlined for every exported text file"
    );
    assert!(data.contains("murs \\u00e0 pipi"), "accented text, escaped");
    assert_eq!(
        data.matches("\"source\":").count(),
        1,
        "Lingo files inlined"
    );
    for f in ["index.html", "viewer.js", "viewer.css"] {
        assert!(out.join(f).is_file(), "{f}");
    }
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn the_page_script_never_parses_strings_as_html_or_code() {
    let js = include_str!("../src/viewer/assets/viewer.js");
    for banned in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "eval(",
        "document.write",
        "new Function",
        "setTimeout(\"",
        "javascript:",
    ] {
        assert!(!js.contains(banned), "viewer.js uses {banned}");
    }
    let html = include_str!("../src/viewer/assets/index.html");
    assert!(!html.contains("<script>"), "no inline scripts");
}

#[test]
fn linked_video_and_sound_get_a_preview() {
    // exported linked media: WAV plays as audio, MP4 as video
    let js = include_str!("../src/viewer/assets/viewer.js");
    assert!(
        js.contains("function isVideo(p)"),
        "viewer.js knows video files"
    );
    assert!(
        js.contains("el(\"video\""),
        "viewer.js shows a video player"
    );
    assert!(js.contains("mp4"), "MP4 counts as video");
}

#[test]
fn controls_reach_the_viewer_as_a_string_never_as_code() {
    // controls.json is read back from the export folder: a tampered file must
    // not become script in data.js
    let out = tempdir("controls");
    std::fs::write(
        out.join("controls.json"),
        "{\"summary\": \"keys F\"}); alert(\"pwned\"); ({\"x\": \"</script>\"",
    )
    .unwrap();
    viewer::build(
        &out,
        "Controls",
        &[MovieExport {
            label: "m".into(),
            dir: String::new(),
            report: hostile_report(),
        }],
    )
    .unwrap();
    let data = std::fs::read_to_string(out.join("data.js")).unwrap();
    assert!(
        data.contains("\"controls\":\""),
        "embedded as a JSON string"
    );
    // the quotes stay escaped, so the text cannot close the string and run
    assert!(!data.contains("F\"}); alert(\"pwned"), "never as raw code");
    assert!(data.contains("F\\\"}); alert(\\\"pwned"), "kept, escaped");
    assert!(!data.contains("</script>"));
    let js = include_str!("../src/viewer/assets/viewer.js");
    assert!(js.contains("function renderControls("), "a Controls page");
    assert!(js.contains("JSON.parse(m.controls)"), "parsed as data");
    std::fs::remove_dir_all(&out).unwrap();
}

#[test]
fn the_viewer_shows_plain_controls_and_compatibility() {
    let out = tempdir("compatview");
    std::fs::write(
        out.join("compat.json"),
        "{\"summary\": \"not supported: flashComponent\", \"items\": []}",
    )
    .unwrap();
    viewer::build(
        &out,
        "Compat",
        &[MovieExport {
            label: "m".into(),
            dir: String::new(),
            report: hostile_report(),
        }],
    )
    .unwrap();
    let data = std::fs::read_to_string(out.join("data.js")).unwrap();
    assert!(data.contains("\"compat\":\""), "embedded as a JSON string");
    let js = include_str!("../src/viewer/assets/viewer.js");
    assert!(js.contains("JSON.parse(m.compat)"), "parsed as data");
    assert!(js.contains("data.lines"), "plain lines shown");
    std::fs::remove_dir_all(&out).unwrap();
}
