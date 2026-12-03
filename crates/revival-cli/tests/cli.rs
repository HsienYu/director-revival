//! Black-box tests of the `revival` binary's argument handling.

use std::process::{Command, Output};

fn revival(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_revival"))
        .args(args)
        .output()
        .expect("run revival")
}

fn s(x: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(x)
}

#[test]
fn version_prints_name_and_version() {
    let out = revival(&[s("--version")]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("revival {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn help_prints_usage_to_stdout() {
    let out = revival(&[s("--help")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage: revival"));
}

#[test]
fn no_arguments_is_a_usage_error() {
    let out = revival(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: revival"));
    assert!(out.stdout.is_empty());
}

#[test]
fn unknown_option_is_named_in_the_error() {
    let out = revival(&[s("--bogus")]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--bogus"));
}

#[cfg(unix)]
#[test]
fn non_utf8_argument_is_an_error_not_a_panic() {
    use std::os::unix::ffi::OsStrExt;
    let out = revival(&[std::ffi::OsStr::from_bytes(b"--\xff\xfe")]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"));
}

// ---------- unpack ----------

fn tempdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("revival-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create temp dir");
    d
}

fn sample(name: &str) -> Option<std::path::PathBuf> {
    // Main checkout's samples/, found through git's common dir (works in worktrees).
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    let common = std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let p = common.parent()?.join("samples").join(name);
    if p.exists() {
        Some(p)
    } else if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
        panic!("sample {name:?} missing");
    } else {
        eprintln!("SKIP: sample {name:?} not found");
        None
    }
}

#[test]
fn unpack_writes_each_embedded_movie() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("unpack");
    let out = revival(&[s("unpack"), input.as_os_str(), s("-o"), out_dir.as_os_str()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let written = out_dir.join("Vigilance 1.0_1.dxr");
    let bytes = std::fs::read(&written).expect("output movie");
    assert_eq!(&bytes[..4], b"RIFX");
    assert_eq!(bytes.len(), 7_959_513);
    assert!(String::from_utf8_lossy(&out.stdout).contains("Vigilance 1.0_1.dxr"));
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn unpack_refuses_to_overwrite_existing_output() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("overwrite");
    std::fs::write(out_dir.join("Vigilance 1.0_1.dxr"), b"keep me").expect("seed");
    let out = revival(&[s("unpack"), input.as_os_str(), s("-o"), out_dir.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        std::fs::read(out_dir.join("Vigilance 1.0_1.dxr")).expect("seed"),
        b"keep me"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("exists"));
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn unpack_of_a_non_director_file_fails_cleanly() {
    let dir = tempdir("notdirector");
    let f = dir.join("notes.txt");
    std::fs::write(&f, b"just some text, not a projector").expect("write");
    let out = revival(&[s("unpack"), f.as_os_str(), s("-o"), dir.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsupported"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unpack_of_a_missing_file_fails_cleanly() {
    let out = revival(&[s("unpack"), s("/nonexistent/revival-test.app")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"));
}

#[test]
fn unpack_without_input_is_a_usage_error() {
    let out = revival(&[s("unpack")]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs an input"));
}

// ---------- export ----------

#[test]
fn export_writes_media_and_manifest() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export");
    let out = revival(&[s("export"), input.as_os_str(), s("-o"), out_dir.as_os_str()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_dir.join("manifest.csv").is_file());
    assert!(out_dir.join("bitmaps/homme").is_dir());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("0 failed"), "{stdout}");
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_refuses_a_directory_with_a_previous_export() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-twice");
    std::fs::write(out_dir.join("manifest.csv"), "keep").expect("seed");
    let out = revival(&[s("export"), input.as_os_str(), s("-o"), out_dir.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("already holds an export"));
    assert_eq!(
        std::fs::read_to_string(out_dir.join("manifest.csv")).expect("seed"),
        "keep"
    );
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_with_unknown_encoding_is_a_usage_error() {
    let out = revival(&[
        s("export"),
        s("whatever.dir"),
        s("--encoding"),
        s("klingon-8"),
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown encoding"));
}

#[test]
fn export_accepts_an_explicit_encoding() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-big5");
    let out = revival(&[
        s("export"),
        input.as_os_str(),
        s("-o"),
        out_dir.as_os_str(),
        s("--encoding"),
        s("big5"),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_dir_all(&out_dir).ok();
}

// ---------- export with ProjectorRays ----------

fn main_checkout() -> Option<std::path::PathBuf> {
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    Some(
        std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
            .parent()?
            .to_path_buf(),
    )
}

fn projectorrays() -> Option<std::path::PathBuf> {
    let rel = "vendor/projectorrays/bin/projectorrays";
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    let found = [Some(here), main_checkout().map(|m| m.join(rel))]
        .into_iter()
        .flatten()
        .find(|p| p.is_file());
    if found.is_none() && std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
        panic!("ProjectorRays not built");
    }
    found
}

fn fixture(name: &str) -> Option<std::path::PathBuf> {
    let rel = std::path::Path::new("fixtures/unpacker/test_files").join(name);
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(&rel);
    let found = [Some(here), main_checkout().map(|m| m.join(&rel))]
        .into_iter()
        .flatten()
        .find(|p| p.exists());
    if found.is_none() && std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
        panic!("fixture {name} missing");
    }
    found
}

fn revival_env(args: &[&std::ffi::OsStr], key: &str, value: &std::ffi::OsStr) -> Output {
    Command::new(env!("CARGO_BIN_EXE_revival"))
        .args(args)
        .env(key, value)
        .output()
        .expect("run revival")
}

fn count_ext(root: &std::path::Path, ext: &str) -> usize {
    let mut n = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == ext) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn export_restores_lingo_with_projectorrays() {
    let (Some(input), Some(pr)) = (sample("Vigilance 1.0.app"), projectorrays()) else {
        return;
    };
    let out_dir = tempdir("export-lingo");
    let out = revival_env(
        &[s("export"), input.as_os_str(), s("-o"), out_dir.as_os_str()],
        "REVIVAL_PROJECTORRAYS",
        pr.as_os_str(),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(count_ext(&out_dir.join("lingo"), "ls"), 38);
    assert_eq!(
        count_ext(&out_dir.join("lingo"), "dir"),
        1,
        "editable movie"
    );
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_no_lingo_skips_projectorrays() {
    let (Some(input), Some(pr)) = (sample("Vigilance 1.0.app"), projectorrays()) else {
        return;
    };
    let out_dir = tempdir("export-nolingo");
    let out = revival_env(
        &[
            s("export"),
            input.as_os_str(),
            s("-o"),
            out_dir.as_os_str(),
            s("--no-lingo"),
        ],
        "REVIVAL_PROJECTORRAYS",
        pr.as_os_str(),
    );
    assert_eq!(out.status.code(), Some(0));
    assert!(!out_dir.join("lingo").exists());
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_without_projectorrays_warns_but_succeeds() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-nopr");
    let out = revival_env(
        &[s("export"), input.as_os_str(), s("-o"), out_dir.as_os_str()],
        "REVIVAL_PROJECTORRAYS",
        s("/nonexistent/projectorrays"),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("Lingo not restored"));
    assert!(
        out_dir.join("manifest.csv").is_file(),
        "media are still exported"
    );
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_decompresses_shockwave_movies_first() {
    let (Some(input), Some(pr)) = (fixture("projector_d120_compressed.exe"), projectorrays())
    else {
        return;
    };
    let out_dir = tempdir("export-dcr");
    let out = revival_env(
        &[s("export"), input.as_os_str(), s("-o"), out_dir.as_os_str()],
        "REVIVAL_PROJECTORRAYS",
        pr.as_os_str(),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_dir.join("manifest.csv").is_file());
    assert!(count_ext(&out_dir.join("lingo"), "ls") >= 1);
    std::fs::remove_dir_all(&out_dir).ok();
}

/// A fake ProjectorRays compiled from Rust: the production sandbox runs no
/// shell, so shell-script fakes cannot run. Behaviour is chosen with
/// REVIVAL_FAKE_MODE, which the sandboxed process inherits.
const FAKE_SRC: &str = r#"
use std::io::Write;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = std::path::Path::new(&args[4]);
    match std::env::var("REVIVAL_FAKE_MODE").as_deref() {
        Ok("crash") => { eprintln!("simulated crash"); std::process::exit(134); }
        Ok("legacy") => { std::fs::write(out.join("script.ls"), b"put \"Don\xd5t\"\n").unwrap(); }
        Ok("ansi") => {
            std::io::stderr().write_all(b"\x1b]0;owned\x07\x1b[31mevil\xe2\x80\xae").unwrap();
            std::process::exit(1);
        }
        _ => std::process::exit(2),
    }
}
"#;

fn fake_projectorrays() -> std::path::PathBuf {
    static FAKE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    FAKE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("revival-fake-pr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("fake dir");
        let src = dir.join("fake.rs");
        let bin = dir.join("projectorrays");
        std::fs::write(&src, FAKE_SRC).expect("fake source");
        let ok = Command::new("rustc")
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .status()
            .expect("rustc");
        assert!(ok.success(), "could not compile the fake decompiler");
        bin
    })
    .clone()
}

fn export_with_fake(input: &std::path::Path, out_dir: &std::path::Path, mode: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_revival"))
        .args([s("export"), input.as_os_str(), s("-o"), out_dir.as_os_str()])
        .env("REVIVAL_PROJECTORRAYS", fake_projectorrays())
        .env("REVIVAL_FAKE_MODE", mode)
        .output()
        .expect("run revival")
}

#[test]
fn export_keeps_media_when_lingo_restoration_fails() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-lingo-fails");
    let out = export_with_fake(&input, &out_dir, "crash");
    assert_eq!(
        out.status.code(),
        Some(1),
        "the Lingo failure must show in the exit code"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Lingo NOT restored") && stdout.contains("simulated crash"),
        "{stdout}"
    );
    assert!(
        out_dir.join("manifest.csv").is_file(),
        "media are still exported"
    );
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn exported_lingo_is_utf8_even_when_projectorrays_writes_legacy_bytes() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-lingo-utf8");
    // Vigilance is a Mac (big-endian) movie, so the default is Mac Roman: 0xD5 is a right quote.
    let out = export_with_fake(&input, &out_dir, "legacy");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ls = std::fs::read_to_string(out_dir.join("lingo/script.ls")).expect("utf-8 lingo");
    assert_eq!(ls, "put \"Don\u{2019}t\"\n");
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn terminal_escapes_from_untrusted_output_are_not_printed() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-ansi");
    let out = export_with_fake(&input, &out_dir, "ansi");
    for stream in [&out.stdout, &out.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(
            !text.contains('\u{1b}') && !text.contains('\u{7}') && !text.contains('\u{202e}'),
            "{text:?}"
        );
    }
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("evil"),
        "message kept, escapes removed"
    );
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_writes_a_viewer_page() {
    let Some(input) = sample("Vigilance 1.0.app") else {
        return;
    };
    let out_dir = tempdir("export-viewer");
    let out = revival(&[
        s("export"),
        input.as_os_str(),
        s("-o"),
        out_dir.as_os_str(),
        s("--no-lingo"),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    for f in ["index.html", "viewer.js", "viewer.css", "data.js"] {
        assert!(out_dir.join(f).is_file(), "{f}");
    }
    assert!(String::from_utf8_lossy(&out.stdout).contains("index.html"));
    std::fs::remove_dir_all(&out_dir).ok();
}

#[test]
fn export_takes_a_folder_as_one_project() {
    let Some(root) = sample("Multilingue") else {
        return;
    };
    let out = tempdir("folder");
    let o = revival(&[
        s("export"),
        root.as_os_str(),
        s("-o"),
        out.as_os_str(),
        s("--no-video"),
        s("--no-lingo"),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = String::from_utf8_lossy(&o.stdout);
    for name in ["Menu:", "Papillon:", "Titre:"] {
        assert!(text.contains(name), "{text}");
    }
    assert!(out.join("index.html").is_file());
    assert!(out.join("Titre/linked/DATA/SONS/00_Prologue.wav").is_file());
}

#[test]
fn export_explains_a_toast_burn_project() {
    let Some(toast) = sample("Multilingue/cdrom Papillon multilingue") else {
        return;
    };
    let out = tempdir("toast");
    let o = revival(&[s("export"), toast.as_os_str(), s("-o"), out.as_os_str()]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("Toast burn project"), "{err}");
}

#[test]
fn export_expands_a_stuffit_archive() {
    let Some(sit) = sample("Multilingue/Le_Papillon.sit") else {
        return;
    };
    if !std::path::Path::new("/opt/homebrew/bin/unar").is_file()
        && !std::path::Path::new("/usr/local/bin/unar").is_file()
    {
        if std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1") {
            panic!("unar not found (brew install unar)");
        }
        eprintln!("SKIP: unar not found");
        return;
    }
    let out = tempdir("sit");
    let o = revival(&[
        s("export"),
        sit.as_os_str(),
        s("-o"),
        out.as_os_str(),
        s("--no-video"),
        s("--no-lingo"),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(text.contains("Le_Papillon"), "{text}");
    assert!(out.join("index.html").is_file());
    std::fs::remove_dir_all(&out).ok();
}
