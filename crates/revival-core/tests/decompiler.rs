#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended
#![cfg(unix)]

//! Running ProjectorRays as an untrusted subprocess: sandboxed, time-limited,
//! and its output copied out under our own naming rules.

mod common;

use revival_core::Error;
use revival_core::decompiler::Decompiler;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("revival-dec-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// A fake `projectorrays` that runs `body` with $IN and $OUT set from
/// `decompile <in> -o <out> ...`.
fn fake(dir: &Path, body: &str) -> PathBuf {
    let p = dir.join("fake-projectorrays");
    std::fs::write(&p, format!("#!/bin/sh\nIN=\"$2\"\nOUT=\"$4\"\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// Fakes are /bin/sh scripts, so they need the test-only shell allowance;
/// the real-ProjectorRays tests below run with the production profile.
fn fake_decompiler(bin: PathBuf) -> Decompiler {
    Decompiler::new(bin).allow_shell_for_tests()
}

fn input(dir: &Path) -> PathBuf {
    let p = dir.join("movie.dxr");
    std::fs::write(&p, b"RIFX").unwrap();
    p
}

fn all_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if std::fs::symlink_metadata(&p).unwrap().is_dir() {
                stack.push(p);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn outputs_are_copied_into_the_destination() {
    let t = tempdir("ok");
    let bin = fake(
        &t,
        "mkdir -p \"$OUT/casts/Internal\"; echo 'on x' > \"$OUT/casts/Internal/MovieScript 1.ls\"; echo RIFX > \"$OUT/movie.dir\"",
    );
    let dest = t.join("dest");
    let d = fake_decompiler(bin);
    let files = d.decompile(&input(&t), &dest).unwrap();
    assert_eq!(
        all_files(&dest),
        ["casts/Internal/MovieScript 1.ls", "movie.dir"]
    );
    assert_eq!(files.len(), 2);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn writes_outside_the_work_directory_are_blocked_by_the_sandbox() {
    let t = tempdir("escape");
    let marker = t.join("escaped.txt");
    let bin = fake(
        &t,
        &format!(
            "echo pwned > '{}'; echo ok > \"$OUT/fine.txt\"",
            marker.display()
        ),
    );
    let d = fake_decompiler(bin);
    let _ = d.decompile(&input(&t), &t.join("dest"));
    assert!(
        !marker.exists(),
        "the sandbox must stop writes outside the work directory"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn symlinks_in_the_output_are_not_followed_or_copied() {
    let t = tempdir("symlink");
    std::fs::write(t.join("secret"), "do not copy").unwrap();
    let bin = fake(
        &t,
        &format!(
            "ln -s '{}' \"$OUT/link.ls\"; echo ok > \"$OUT/real.ls\"",
            t.join("secret").display()
        ),
    );
    let dest = t.join("dest");
    fake_decompiler(bin).decompile(&input(&t), &dest).unwrap();
    assert_eq!(all_files(&dest), ["real.ls"]);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn hostile_output_names_are_sanitised() {
    let t = tempdir("names");
    let bin = fake(
        &t,
        "mkdir -p \"$OUT/..hidden\"; echo x > \"$OUT/..hidden/a|b?.ls\"",
    );
    let dest = t.join("dest");
    fake_decompiler(bin).decompile(&input(&t), &dest).unwrap();
    let files = all_files(&dest);
    assert_eq!(files.len(), 1);
    assert!(
        !files[0].starts_with('.') && !files[0].contains(['|', '?']),
        "{files:?}"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn a_hanging_decompiler_is_killed_at_the_timeout() {
    let t = tempdir("hang");
    let bin = fake(&t, "sleep 30");
    let d = fake_decompiler(bin).with_timeout(Duration::from_secs(1));
    let start = Instant::now();
    let r = d.decompile(&input(&t), &t.join("dest"));
    assert!(
        matches!(r, Err(Error::Tool(ref m)) if m.contains("timed out")),
        "{r:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn a_crashing_decompiler_reports_its_message() {
    let t = tempdir("crash");
    let bin = fake(&t, "echo 'expected VWFM chunk' >&2; exit 134");
    let r = fake_decompiler(bin).decompile(&input(&t), &t.join("dest"));
    assert!(
        matches!(r, Err(Error::Tool(ref m)) if m.contains("VWFM")),
        "{r:?}"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn a_missing_binary_is_a_clear_error() {
    let t = tempdir("missing");
    let r = fake_decompiler(t.join("no-such-binary")).decompile(&input(&t), &t.join("dest"));
    assert!(
        matches!(r, Err(Error::Tool(ref m)) if m.contains("no-such-binary")),
        "{r:?}"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

// ---------- the real ProjectorRays ----------

#[test]
fn real_projectorrays_restores_vigilance_lingo() {
    let Some(bin) = common::projectorrays() else {
        return;
    };
    let Some(sample) = common::require_sample("Vigilance 1.0.app") else {
        return;
    };
    let t = tempdir("real");
    let raw = std::fs::read(sample).unwrap();
    let e = revival_core::container::find_embedded(&raw)[0];
    let movie = t.join("Vigilance.dxr");
    std::fs::write(&movie, revival_core::container::extract(&raw, &e).unwrap()).unwrap();
    let dest = t.join("dest");
    let files = Decompiler::new(bin).decompile(&movie, &dest).unwrap();
    let lingo = files
        .iter()
        .filter(|f| f.extension().is_some_and(|x| x == "ls"))
        .count();
    assert_eq!(lingo, 38, "Lingo scripts, as in the manual recovery");
    assert!(
        files
            .iter()
            .any(|f| f.extension().is_some_and(|x| x == "dir")),
        "editable movie"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn real_projectorrays_decompresses_a_shockwave_movie() {
    let Some(bin) = common::projectorrays() else {
        return;
    };
    let Some(fixture) = common::require_fixture("projector_d120_compressed.exe") else {
        return;
    };
    let t = tempdir("dcr");
    let c = revival_core::container::open(&fixture).unwrap();
    let e = revival_core::container::find_embedded(&c.data)[0];
    let dcr = t.join("movie.dcr");
    std::fs::write(&dcr, revival_core::container::extract(&c.data, &e).unwrap()).unwrap();
    let files = Decompiler::new(bin)
        .decompile(&dcr, &t.join("dest"))
        .unwrap();
    let dir = files
        .iter()
        .find(|f| f.extension().is_some_and(|x| x == "dir"))
        .unwrap();
    let bytes = std::fs::read(dir).unwrap();
    revival_core::riff::Movie::parse(&bytes).unwrap();
    std::fs::remove_dir_all(&t).unwrap();
}

// ---------- security-review hardening ----------

#[test]
fn reading_files_outside_the_work_directory_is_blocked() {
    let t = tempdir("read-escape");
    let secret = t.join("secret.txt");
    std::fs::write(&secret, "TOP-SECRET-MARKER").unwrap();
    let bin = fake(
        &t,
        &format!(
            "cat '{}' > \"$OUT/stolen.ls\"; echo ok > \"$OUT/fine.ls\"",
            secret.display()
        ),
    );
    let dest = t.join("dest");
    let _ = fake_decompiler(bin).decompile(&input(&t), &dest);
    for f in all_files(&dest) {
        let body = std::fs::read_to_string(dest.join(&f)).unwrap_or_default();
        assert!(
            !body.contains("TOP-SECRET-MARKER"),
            "{f} contains data read from outside the sandbox"
        );
    }
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn the_input_is_readable_inside_the_sandbox() {
    let t = tempdir("read-input");
    let bin = fake(&t, "cp \"$IN\" \"$OUT/copy.dxr\"");
    let dest = t.join("dest");
    fake_decompiler(bin).decompile(&input(&t), &dest).unwrap();
    assert_eq!(std::fs::read(dest.join("copy.dxr")).unwrap(), b"RIFX");
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn output_beyond_the_limit_is_refused() {
    let t = tempdir("limit");
    let bin = fake(&t, "head -c 5000 /dev/zero > \"$OUT/big.ls\"");
    let r = fake_decompiler(bin)
        .with_output_limit(1000)
        .decompile(&input(&t), &t.join("dest"));
    assert!(
        matches!(r, Err(Error::Tool(ref m)) if m.contains("limit")),
        "{r:?}"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn error_messages_are_safe_to_print() {
    let t = tempdir("ansi");
    let bin = fake(
        &t,
        "printf '\\033[2J\\033[31mboom\\342\\200\\256%0500d' 0 >&2; exit 1",
    );
    let r = fake_decompiler(bin).decompile(&input(&t), &t.join("dest"));
    let Err(Error::Tool(m)) = r else {
        panic!("{r:?}")
    };
    assert!(m.contains("boom"), "{m}");
    assert!(
        !m.chars().any(|c| c.is_control() || c == '\u{202e}'),
        "{m:?}"
    );
    assert!(
        m.chars().count() < 600,
        "message is bounded: {}",
        m.chars().count()
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn writable_by_others_binaries_are_not_trusted() {
    let t = tempdir("trust");
    let bin = fake(&t, "true");
    assert!(revival_core::decompiler::is_trusted_binary(&bin));
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        !revival_core::decompiler::is_trusted_binary(&bin),
        "world-writable"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn locate_does_not_search_ancestor_directories() {
    let t = tempdir("locate");
    // a projectorrays planted two levels above the executable must not be used
    let exe_dir = t.join("a/b/app");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let exe = exe_dir.join("revival");
    std::fs::write(&exe, "").unwrap();
    std::fs::write(t.join("a/projectorrays"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(
        t.join("a/projectorrays"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert!(Decompiler::locate_from(None, Some(&exe)).is_none());
    // next to the executable is fine
    let sibling = fake(&exe_dir, "true");
    std::fs::rename(&sibling, exe_dir.join("projectorrays")).unwrap();
    assert_eq!(
        Decompiler::locate_from(None, Some(&exe)).unwrap().binary,
        exe_dir.join("projectorrays")
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn the_production_profile_runs_no_shell() {
    let t = tempdir("noshell");
    let bin = fake(&t, "echo ok > \"$OUT/x.ls\"");
    let r = Decompiler::new(bin).decompile(&input(&t), &t.join("dest"));
    assert!(
        r.is_err(),
        "a shell script must not run under the production profile: {r:?}"
    );
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn binaries_in_writable_by_others_directories_are_not_trusted() {
    let t = tempdir("trust-dirs");
    let open = t.join("open");
    std::fs::create_dir_all(&open).unwrap();
    let bin = fake(&open, "true");
    assert!(revival_core::decompiler::is_trusted_binary(&bin));
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        !revival_core::decompiler::is_trusted_binary(&bin),
        "world-writable parent"
    );
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o775)).unwrap();
    assert!(
        !revival_core::decompiler::is_trusted_binary(&bin),
        "group-writable parent not owned by root"
    );
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(
        revival_core::decompiler::is_trusted_binary(&bin),
        "sticky like /tmp is fine"
    );
    std::fs::set_permissions(&t, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        !revival_core::decompiler::is_trusted_binary(&bin),
        "any world-writable ancestor"
    );
    std::fs::set_permissions(&t, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn an_untrusted_binary_is_refused_at_run_time() {
    let t = tempdir("untrusted-run");
    let bin = fake(&t, "echo ok > \"$OUT/x.ls\"");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o777)).unwrap();
    let r = fake_decompiler(bin).decompile(&input(&t), &t.join("dest"));
    assert!(
        matches!(r, Err(Error::Tool(ref m)) if m.contains("not trusted")),
        "{r:?}"
    );
    std::fs::remove_dir_all(&t).unwrap();
}
