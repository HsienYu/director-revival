#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Archives (StuffIt, BinHex, Compact Pro, zip) expanded by The Unarchiver's
//! `unar` inside the sandbox, data forks only, with names sanitised on the
//! way out, one nested level, and a byte and file budget. The expanded
//! folder lives as long as the source.

mod common;

use revival_core::archive::Unarchiver;
use revival_core::disc::{self, DiscKind};
use revival_core::pipeline::{Linking, Source, open_source, open_source_with};
use std::path::{Path, PathBuf};
use std::process::Command;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "revival-archive-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// Tests that check for leftover temporary folders run one at a time, so
/// another test's folders are never mistaken for leftovers.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// unar from the usual places; `None` with a SKIP line, or a failure when
/// samples are required.
fn unar() -> Option<Unarchiver> {
    let u = Unarchiver::locate();
    if u.is_none() {
        if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
            panic!("unar not found (brew install unar)");
        }
        eprintln!("SKIP: unar not found (brew install unar)");
    }
    u
}

/// Run a Python script (isolated mode, from outside the data folder) with
/// `args`; `false` with a SKIP line if Python is unavailable.
fn python(script: &str, args: &[&Path]) -> bool {
    let ok = Command::new("/usr/bin/python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .args(args)
        .current_dir(std::env::temp_dir())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("SKIP: python3 could not build the test archive");
    }
    ok
}

/// Every path under `dir` (relative), and whether any is a symlink.
fn tree(dir: &Path) -> (Vec<String>, bool) {
    let mut names = Vec::new();
    let mut link = false;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = std::fs::symlink_metadata(e.path()).unwrap();
            link |= m.file_type().is_symlink();
            names.push(
                e.path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            );
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    names.sort();
    (names, link)
}

#[test]
fn archives_are_recognised_by_content() {
    let dir = tmp("kinds");
    let cases: [(&str, Vec<u8>); 4] = [
        ("a.sit", {
            let mut v = b"SIT!\0\0\0\0\0\0rLau".to_vec();
            v.resize(256, 0);
            v
        }),
        ("b.sit", {
            let mut v = b"StuffIt (c)1997-2001 Aladdin Systems".to_vec();
            v.resize(256, 0);
            v
        }),
        (
            "c.hqx",
            b"\r\n(This file must be converted with BinHex 4.0)\r\n:!!\r\n".to_vec(),
        ),
        ("d.zip", b"PK\x03\x04\x14\0\0\0".to_vec()),
    ];
    for (name, bytes) in cases {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        assert!(
            matches!(disc::detect(&p).unwrap(), DiscKind::Archive(_)),
            "{name}"
        );
    }
}

#[test]
fn without_unar_an_archive_is_explained_with_how_to_get_it() {
    let dir = tmp("nounar");
    let p = dir.join("x.sit");
    let mut v = b"StuffIt (c)1997-2001 Aladdin Systems".to_vec();
    v.resize(256, 0);
    std::fs::write(&p, v).unwrap();
    let e = open_source_with(&p, None).unwrap_err().to_string();
    assert!(e.contains("brew install unar"), "{e}");
    let kind = disc::detect(&p).unwrap();
    assert!(disc::explain(&kind).contains("StuffIt"));
}

#[test]
fn unar_is_found_only_where_it_is_trusted() {
    // nothing given, nothing found
    assert!(Unarchiver::locate_from(None, &[]).is_none());
    // a missing explicit path is not replaced by a candidate
    let any = Path::new("/opt/homebrew/bin/unar");
    assert!(Unarchiver::locate_from(Some(Path::new("/nonexistent/unar")), &[any]).is_none());
    // a binary others can write to is refused
    let dir = tmp("untrusted");
    let fake = dir.join("unar");
    std::fs::write(&fake, b"#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o777)).unwrap();
    }
    assert!(Unarchiver::locate_from(Some(&fake), &[]).is_none());
}

#[test]
fn the_le_papillon_stuffit_archive_is_expanded_and_exported() {
    let _serial = serial();
    let Some(sit) = common::require_sample("Multilingue/Le_Papillon.sit") else {
        return;
    };
    let Some(unar) = unar() else {
        return;
    };
    let out = tmp("papillon-out");
    let folder;
    {
        let src = open_source_with(&sit, Some(&unar)).unwrap();
        let Source::Archive { archive, .. } = &src else {
            panic!("expected an archive")
        };
        assert_eq!(archive, &sit.canonicalize().unwrap());
        folder = src.scratch().unwrap().to_path_buf();
        let (names, link) = tree(&folder);
        // the data fork only: no resource fork sidecar
        assert_eq!(names, vec!["Le_Papillon.osx"]);
        assert!(!link);
        assert_eq!(
            std::fs::metadata(folder.join("Le_Papillon.osx"))
                .unwrap()
                .len(),
            13_215_844
        );
        let summary = src
            .export(&out, &Default::default(), None, Some(Linking::default()))
            .unwrap();
        assert_eq!(summary.title, "Le_Papillon");
        assert!(!summary.movies.is_empty());
        assert!(
            summary.movies.iter().any(|m| m.outcome.is_ok()),
            "{:?}",
            summary
                .movies
                .iter()
                .map(|m| (&m.label, &m.outcome))
                .collect::<Vec<_>>()
        );
        assert!(out.join("index.html").is_file());
    }
    assert!(
        !folder.exists(),
        "the expanded folder is removed with the source"
    );
    // and through the default lookup too
    drop(open_source(&sit).unwrap());
}

#[test]
fn a_hostile_zip_writes_nothing_outside_and_its_names_are_sanitised() {
    let _serial = serial();
    let Some(unar) = unar() else {
        return;
    };
    let dir = tmp("hostile");
    let zip = dir.join("hostile.zip");
    let marker = format!("revival-evil-{}", std::process::id());
    let script = r#"
import sys, zipfile
path, marker = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(path, "w") as z:
    z.writestr("../" + marker + "-up.txt", "x")
    z.writestr("a/../../" + marker + "-up2.txt", "x")
    z.writestr("/tmp/" + marker + "-abs.txt", "x")
    z.writestr("dir/ok.txt", "fine")
    z.writestr("bad\x1bname\u202e.txt", "x")
    z.writestr("CON", "x")
    link = zipfile.ZipInfo("link")
    link.create_system = 3
    link.external_attr = 0o120777 << 16
    z.writestr(link, "/etc/passwd")
    z.writestr("dir/sidecar.rsrc", b"\x00\x05\x16\x07appledouble")
    z.writestr("dir/notes.rsrc", "a real file that happens to end in .rsrc")
    z.writestr("__MACOSX/dir/._ok.txt", b"\x00\x05\x16\x07appledouble")
"#;
    if !python(script, &[&zip, Path::new(&marker)]) {
        return;
    }
    let dest = tmp("hostile-out");
    let written = unar.extract(&zip, &dest).unwrap();
    assert!(!written.is_empty());
    let (names, link) = tree(&dest);
    assert!(!link, "symlinks are never copied out: {names:?}");
    assert!(names.contains(&"dir/ok.txt".to_owned()), "{names:?}");
    assert!(names.contains(&"dir/notes.rsrc".to_owned()), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("sidecar")), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("MACOSX")), "{names:?}");
    for n in &names {
        for part in n.split('/') {
            assert_eq!(
                revival_core::paths::safe_file_stem(part),
                part,
                "{n:?} is not a safe name"
            );
        }
    }
    // nothing escaped next to the archive, into its parent or into /tmp
    assert_eq!(tree(&dir).0, vec!["hostile.zip"]);
    for d in [
        std::env::temp_dir(),
        PathBuf::from("/tmp"),
        dir.parent().unwrap().to_path_buf(),
    ] {
        let escaped: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(&marker))
            .collect();
        assert!(escaped.is_empty(), "{escaped:?} in {}", d.display());
    }
    assert_eq!(std::fs::read(dest.join("dir/ok.txt")).unwrap(), b"fine");
}

#[test]
fn archives_inside_archives_are_expanded_one_level_only() {
    let _serial = serial();
    let Some(unar) = unar() else {
        return;
    };
    let dir = tmp("nested");
    let zip = dir.join("outer.zip");
    let script = r#"
import io, sys, zipfile
def make(entries):
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w") as z:
        for name, data in entries:
            z.writestr(name, data)
    return b.getvalue()
inner2 = make([("deep.txt", "too deep")])
inner = make([("middle.txt", "one level down"), ("inner2.zip", inner2)])
open(sys.argv[1], "wb").write(make([("top.txt", "top"), ("inner.zip", inner)]))
"#;
    if !python(script, &[&zip]) {
        return;
    }
    let dest = tmp("nested-out");
    unar.extract(&zip, &dest).unwrap();
    let (names, _) = tree(&dest);
    assert!(names.contains(&"top.txt".to_owned()), "{names:?}");
    assert!(
        names.iter().any(|n| n.ends_with("/middle.txt")),
        "the inner archive is expanded: {names:?}"
    );
    assert!(
        names.iter().any(|n| n.ends_with("inner2.zip")),
        "the archive two levels down stays a file: {names:?}"
    );
    assert!(!names.iter().any(|n| n.ends_with("deep.txt")), "{names:?}");
}

#[test]
fn an_archive_over_budget_is_refused_and_leaves_nothing() {
    let _serial = serial();
    let Some(unar) = unar() else {
        return;
    };
    let dir = tmp("bomb");
    let zip = dir.join("bomb.zip");
    let script = r#"
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("zeros.bin", b"\0" * (4 * 1024 * 1024))
    for i in range(50):
        z.writestr("f%d.txt" % i, "x")
"#;
    if !python(script, &[&zip]) {
        return;
    }
    let small = unar.clone().with_limits(1024 * 1024, 100_000);
    let dest = tmp("bomb-out");
    let e = small.extract(&zip, &dest).unwrap_err().to_string();
    assert!(e.contains("limit"), "{e}");
    let few = unar.clone().with_limits(1 << 30, 10);
    let dest2 = tmp("bomb-out2");
    let e = few.extract(&zip, &dest2).unwrap_err().to_string();
    assert!(e.contains("limit"), "{e}");
    // through open_source nothing is left behind either
    let before = leftovers();
    assert!(open_source_with(&zip, Some(&small)).is_err());
    assert!(leftovers().is_subset(&before), "temporary folders left");
}

#[test]
fn a_corrupt_archive_is_an_error_not_a_panic() {
    let _serial = serial();
    let Some(unar) = unar() else {
        return;
    };
    let dir = tmp("corrupt");
    let p = dir.join("broken.sit");
    let mut v = b"StuffIt (c)1997-2001 Aladdin Systems, http://www.aladdinsys.com/StuffIt/\r\n\x1a"
        .to_vec();
    v.extend(std::iter::repeat_n(0xA5u8, 4096));
    std::fs::write(&p, v).unwrap();
    let before = leftovers();
    let e = open_source_with(&p, Some(&unar)).unwrap_err().to_string();
    assert!(e.contains("StuffIt archive could not be expanded"), "{e}");
    assert!(!e.contains("decompiler"), "{e}");
    assert!(leftovers().is_subset(&before));
}

#[test]
fn unar_is_stopped_while_it_writes_past_the_budget() {
    let _serial = serial();
    let Some(unar) = unar() else {
        return;
    };
    let dir = tmp("fill");
    let zip = dir.join("fill.zip");
    // 512 MB of zeros, under a megabyte compressed
    let script = r#"
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    with z.open("zeros.bin", "w") as f:
        chunk = b"\0" * (1 << 20)
        for _ in range(512):
            f.write(chunk)
"#;
    if !python(script, &[&zip]) {
        return;
    }
    assert!(std::fs::metadata(&zip).unwrap().len() < 4 << 20);
    let small = unar.with_limits(1024 * 1024, 100_000);
    let dest = tmp("fill-out");
    let e = small.extract(&zip, &dest).unwrap_err().to_string();
    // only the watcher names the input; the copy-out check does not
    assert!(
        e.contains("exceeds the limit") && e.contains(&format!(" on {}", zip.display())),
        "{e}"
    );
    assert!(tree(&dest).0.is_empty(), "nothing copied out");
}

#[test]
fn a_binhex_wrapped_zip_is_expanded_through_one_nested_level() {
    let _serial = serial();
    let Some(unar) = unar() else {
        return;
    };
    let dir = tmp("hqx");
    let (zip, hqx) = (dir.join("work.zip"), dir.join("work.zip.hqx"));
    let script = r#"
import sys, warnings, zipfile
warnings.simplefilter("ignore")
import binhex
with zipfile.ZipFile(sys.argv[1], "w") as z:
    z.writestr("Movie.dir", "XFIR")
binhex.binhex(sys.argv[1], sys.argv[2])
"#;
    if !python(script, &[&zip, &hqx]) {
        return;
    }
    assert_eq!(
        disc::detect(&hqx).unwrap(),
        DiscKind::Archive("BinHex".into())
    );
    let dest = tmp("hqx-out");
    unar.extract(&hqx, &dest).unwrap();
    let (names, _) = tree(&dest);
    assert!(
        names.iter().any(|n| n.ends_with("contents/Movie.dir")),
        "{names:?}"
    );
}

/// Our temporary folders for archives and unar runs, by name.
fn leftovers() -> std::collections::BTreeSet<String> {
    let pid = format!("-{}-", std::process::id());
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            (n.starts_with("revival-arc-") || n.starts_with("revival-unar-")) && n.contains(&pid)
        })
        .collect()
}
