#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Where the app writes exports, and which paths it agrees to open.

use revival_app::places::{allocate_output, is_inside};
use std::path::PathBuf;

fn tempdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("revival-app-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

#[test]
fn outputs_are_named_after_the_input_and_never_reused() {
    let root = tempdir("alloc");
    let a = allocate_output(&root, "Vigilance 1.0").unwrap();
    assert_eq!(a, root.join("Vigilance 1.0"));
    assert!(a.is_dir(), "created");
    let b = allocate_output(&root, "Vigilance 1.0").unwrap();
    assert_eq!(b, root.join("Vigilance 1.0 (2)"));
    let c = allocate_output(&root, "Vigilance 1.0").unwrap();
    assert_eq!(c, root.join("Vigilance 1.0 (3)"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn hostile_input_names_stay_inside_the_root() {
    let root = tempdir("hostile");
    for name in [
        "../../escape",
        "/etc",
        "..",
        "a/b",
        "CON",
        "\u{202e}gpj.exe",
    ] {
        let out = allocate_output(&root, name).unwrap();
        assert!(
            out.starts_with(&root) && out.parent().unwrap() == root,
            "{name:?} -> {}",
            out.display()
        );
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_paths_inside_an_export_may_be_opened() {
    let root = tempdir("inside");
    let export = allocate_output(&root, "movie").unwrap();
    std::fs::write(export.join("index.html"), "x").unwrap();
    assert!(is_inside(&export, &export.join("index.html")));
    assert!(is_inside(&export, &export));
    assert!(!is_inside(&export, &root.join("other.html")));
    assert!(
        !is_inside(&export, &export.join("../other.html")),
        "dot-dot"
    );
    assert!(!is_inside(&export, std::path::Path::new("/etc/hosts")));
    std::os::unix::fs::symlink("/etc/hosts", export.join("link.html")).unwrap();
    assert!(
        !is_inside(&export, &export.join("link.html")),
        "symlink pointing outside"
    );
    assert!(
        !is_inside(&export, &export.join("missing.html")),
        "must exist"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

// ---------- revival:// resolution (serves movies to the player) ----------

use revival_app::places::resolve_served;

fn served_fixture(tag: &str) -> (PathBuf, PathBuf) {
    let root = tempdir(tag);
    let export = allocate_output(&root, "Vigilance 1.0").unwrap();
    std::fs::create_dir_all(export.join("movie")).unwrap();
    std::fs::write(export.join("movie/Vigilance 1.0_1.dxr"), b"RIFX").unwrap();
    std::fs::write(root.join("secret.txt"), b"outside").unwrap();
    (root, export)
}

#[test]
fn a_movie_inside_an_export_is_served() {
    let (root, export) = served_fixture("serve-ok");
    let exports = vec![export.clone()];
    assert_eq!(
        resolve_served(&exports, "/0/movie/Vigilance%201.0_1.dxr"),
        Some(
            export
                .join("movie/Vigilance 1.0_1.dxr")
                .canonicalize()
                .unwrap()
        )
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn nothing_outside_the_exports_is_served() {
    let (root, export) = served_fixture("serve-hostile");
    std::os::unix::fs::symlink(root.join("secret.txt"), export.join("movie/link.dxr")).unwrap();
    let exports = vec![export];
    for hostile in [
        "/0/../secret.txt",
        "/0/%2e%2e/secret.txt",
        "/0/movie/%2E%2E/%2E%2E/secret.txt",
        "/0/..%2Fsecret.txt",
        "/0/movie%2F..%2F..%2Fsecret.txt",
        "/1/movie/Vigilance%201.0_1.dxr",
        "/-1/x",
        "/abc/x",
        "//etc/hosts",
        "/0//etc/hosts",
        "/0/movie/link.dxr",
        "/0/movie",
        "/0/",
        "",
        "/0/movie/%zz.dxr",
        "/0/movie/a%00.dxr",
    ] {
        assert_eq!(resolve_served(&exports, hostile), None, "{hostile:?}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn encoded_paths_resolve_back_to_the_same_file() {
    use revival_app::places::encode_path;
    let (root, export) = served_fixture("roundtrip");
    let odd = export.join("movie/a #b?c%d 監視.dxr");
    std::fs::write(&odd, b"RIFX").unwrap();
    let exports = vec![export.clone()];
    for rel in ["movie/Vigilance 1.0_1.dxr", "movie/a #b?c%d 監視.dxr"] {
        let url_path = format!("/0/{}", encode_path(std::path::Path::new(rel)));
        assert!(!url_path.contains([' ', '#', '?']), "{url_path}");
        assert_eq!(
            resolve_served(&exports, &url_path),
            Some(export.join(rel).canonicalize().unwrap()),
            "{rel}"
        );
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_issued_movies_are_served_not_other_export_files() {
    use revival_app::places::serve_allowed;
    let (root, export) = served_fixture("issued");
    std::fs::write(export.join("manifest.csv"), "cast,member\n").unwrap();
    let movie = export
        .join("movie/Vigilance 1.0_1.dxr")
        .canonicalize()
        .unwrap();
    let exports = vec![export.clone()];
    let playable = vec![movie.clone()];
    assert_eq!(
        serve_allowed(&exports, &playable, "/0/movie/Vigilance%201.0_1.dxr"),
        Some(movie)
    );
    assert_eq!(
        serve_allowed(&exports, &playable, "/0/manifest.csv"),
        None,
        "inside the export but not a played movie"
    );
    assert_eq!(
        serve_allowed(&exports, &[], "/0/movie/Vigilance%201.0_1.dxr"),
        None,
        "nothing issued yet"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_reexport_replaces_the_folder_in_one_step() {
    use revival_app::places::{allocate_scratch, swap_in};
    let root = tempdir("swap");
    let old = root.join("Vigilance");
    std::fs::create_dir_all(old.join("movie")).unwrap();
    std::fs::write(old.join("old.txt"), b"old").unwrap();
    let new = allocate_scratch(&root, "Vigilance").unwrap();
    assert!(new.starts_with(&root) && new != old);
    assert!(
        new.file_name().unwrap().to_string_lossy().starts_with('.'),
        "hidden while being written"
    );
    std::fs::write(new.join("new.txt"), b"new").unwrap();
    swap_in(&root, &old, &new).unwrap();
    assert!(old.join("new.txt").exists() && !old.join("old.txt").exists());
    assert!(!new.exists());
    let left: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(
        left,
        vec![std::ffi::OsString::from("Vigilance")],
        "nothing left behind"
    );
}

#[test]
fn a_failed_swap_leaves_the_old_export_alone() {
    use revival_app::places::swap_in;
    let root = tempdir("swapfail");
    let old = root.join("Vigilance");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("old.txt"), b"old").unwrap();
    assert!(swap_in(&root, &old, &root.join(".missing")).is_err());
    assert_eq!(std::fs::read(old.join("old.txt")).unwrap(), b"old");
    // never outside the export root
    let outside = tempdir("elsewhere");
    assert!(swap_in(&root, &outside, &root.join("Vigilance")).is_err());
    assert!(outside.exists());
}

fn play_dir(tag: &str) -> PathBuf {
    let play = tempdir(tag).join("play");
    std::fs::create_dir_all(play.join("DATA/VIDEOS")).unwrap();
    std::fs::write(play.join("Menu.dir"), b"RIFX").unwrap();
    std::fs::write(play.join("Papillon.dir"), b"RIFX").unwrap();
    std::fs::write(play.join("DATA/VIDEOS/a.mp4"), b"mp4").unwrap();
    std::fs::write(play.join("unlisted.txt"), b"x").unwrap();
    play.canonicalize().unwrap()
}

fn links(play: &std::path::Path, json: &str) {
    std::fs::write(play.join("links.json"), json).unwrap();
}

#[test]
fn a_playable_layout_serves_exactly_what_its_links_list() {
    use revival_app::places::play_allowlist;
    let play = play_dir("play-allow");
    links(
        &play,
        r#"{ "start": "Menu.dir", "movies": ["Menu.dir", "Papillon.dir"],
        "links": { "data/videos/a.mov": { "url": "DATA/VIDEOS/a.mp4", "kind": "video" } } }"#,
    );
    let mut got = play_allowlist(&play).unwrap();
    got.sort();
    let mut want = vec![
        play.join("DATA/VIDEOS/a.mp4"),
        play.join("Menu.dir"),
        play.join("Papillon.dir"),
        play.join("links.json"),
    ];
    want.sort();
    assert_eq!(got, want, "not unlisted.txt");
}

#[test]
fn hostile_links_files_cannot_reach_outside_the_layout() {
    use revival_app::places::play_allowlist;
    let play = play_dir("play-hostile");
    let outside = play.parent().unwrap().join("secret.txt");
    std::fs::write(&outside, b"secret").unwrap();
    std::os::unix::fs::symlink(&outside, play.join("link.mp4")).unwrap();
    links(
        &play,
        r#"{ "start": "../secret.txt", "movies": ["Menu.dir", "/etc/passwd", "../secret.txt", "DATA/../../secret.txt", "%2e%2e/secret.txt"],
        "links": {
          "a": { "url": "link.mp4", "kind": "video" },
          "b": { "url": "DATA/VIDEOS", "kind": "video" },
          "c": { "url": "missing.mp4", "kind": "video" },
          "d": { "url": 42, "kind": "video" } } }"#,
    );
    let got = play_allowlist(&play).unwrap();
    assert!(got.iter().all(|p| p.starts_with(&play)), "{got:?}");
    assert!(
        !got.iter()
            .any(|p| p.ends_with("secret.txt") || p.ends_with("link.mp4") || p.ends_with("VIDEOS")),
        "{got:?}"
    );
    assert!(got.contains(&play.join("Menu.dir")));
    // not JSON, or absurdly large: nothing but an error
    links(&play, "not json");
    assert!(play_allowlist(&play).is_err());
    links(
        &play,
        &format!("{{\"movies\": [\"{}\"]}}", "a".repeat(5_000_000)),
    );
    assert!(play_allowlist(&play).is_err());
}

#[test]
fn served_files_get_their_content_type() {
    use revival_app::places::content_type;
    for (name, kind) in [
        ("Papillon.dir", "application/x-director"),
        ("X.DXR", "application/x-director"),
        ("links.json", "application/json"),
        ("a.mp4", "video/mp4"),
        ("s.wav", "audio/wav"),
        ("i.png", "image/png"),
        ("weird.exe", "application/octet-stream"),
    ] {
        assert_eq!(content_type(std::path::Path::new(name)), kind, "{name}");
    }
}

fn fresh(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("revival-trash-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

#[test]
fn only_an_exports_own_folder_may_be_deleted() {
    use revival_app::places::deletable_export;
    let base = fresh("own");
    let root = base.join("Director Revival");
    let work = root.join("Work");
    std::fs::create_dir_all(work.join("movie")).unwrap();
    std::fs::create_dir_all(base.join("Private")).unwrap();
    let source = base.join("Work.app");
    let ok = |p: &std::path::Path| deletable_export(&root, p, &source, &[]);
    assert_eq!(ok(&work).unwrap(), Some(work.clone()));
    assert_eq!(ok(&root.join("Gone")).unwrap(), None, "already deleted");
    // never the export root, something above or beside it, or a part of an export
    assert!(ok(&root).is_err());
    assert!(ok(&base).is_err());
    assert!(ok(&base.join("Private")).is_err());
    assert!(ok(&root.join("../Private")).is_err());
    assert!(ok(&work.join("movie")).is_err());
    // a link in the export root that leads out of it
    std::os::unix::fs::symlink(base.join("Private"), root.join("Link")).unwrap();
    assert!(ok(&root.join("Link")).is_err());
    // not while it holds the original work, or another entry's export
    assert!(deletable_export(&root, &work, &work.join("movie"), &[]).is_err());
    assert!(deletable_export(&root, &work, &source, std::slice::from_ref(&work)).is_err());
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_folder_moved_to_the_trash_is_gone_and_can_be_put_back() {
    let base = fresh("move");
    let dir = base.join("revival trash test");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), b"a").unwrap();
    let there = revival_app::places::move_to_trash(&dir).unwrap();
    assert!(!dir.exists());
    assert_ne!(there, dir);
    // take it out of the user's Trash again (may need Full Disk Access)
    if std::fs::rename(&there, &dir).is_ok() {
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"a");
    } else {
        eprintln!("left in the Trash: {}", there.display());
    }
    std::fs::remove_dir_all(&base).unwrap();
}
