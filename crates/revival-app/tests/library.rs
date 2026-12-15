#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The saved library: what was added before, kept across launches. The file
//! is read back from disk, so every path in it is checked again on load.

use revival_app::library::{Entry, Library, StoredMovie, fingerprint};
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-lib-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

/// An export folder under `root` with one saved movie, like the pipeline writes.
fn export(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("movie")).unwrap();
    std::fs::write(dir.join("movie").join(format!("{name}_1.dxr")), b"XFIR").unwrap();
    std::fs::write(dir.join("index.html"), b"<!doctype html>").unwrap();
    dir
}

fn entry(out_dir: &Path, fp: &str) -> Entry {
    let name = out_dir
        .file_name()
        .map_or("root".into(), |n| n.to_string_lossy().into_owned());
    Entry {
        id: fp[..12].to_owned(),
        fingerprint: fp.to_owned(),
        encoding: None,
        source: PathBuf::from("/nowhere/Vigilance 1.0.app"),
        title: name.clone(),
        out_dir: out_dir.to_path_buf(),
        added: 1,
        incomplete: 0,
        lingo_available: true,
        viewer: true,
        movies: vec![StoredMovie {
            label: format!("{name}_1"),
            rel_dir: String::new(),
            exported: 3,
            unsupported: 0,
            skipped: 0,
            failed: 0,
            lingo: "2".into(),
            error: None,
            controls: None,
        }],
        content: None,
    }
}

const FP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const FP2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn fingerprint_depends_on_the_bytes_and_the_encoding() {
    let a = fingerprint(b"XFIR movie", None);
    assert_eq!(a.len(), 64);
    assert_eq!(a, fingerprint(b"XFIR movie", None));
    assert_ne!(a, fingerprint(b"XFIR movie!", None));
    assert_ne!(a, fingerprint(b"XFIR movie", Some("big5")));
    assert_eq!(
        fingerprint(b"x", Some("auto")),
        fingerprint(b"x", None),
        "auto is the default"
    );
}

#[test]
fn a_saved_library_loads_back() {
    let root = tmp("root");
    let state = tmp("state");
    let file = state.join("library.json");
    let mut lib = Library::default();
    lib.upsert(entry(&export(&root, "Vigilance"), FP));
    lib.save(&file).unwrap();
    let (back, note) = Library::load(&file, &root);
    assert!(note.is_none());
    assert_eq!(back.entries.len(), 1);
    assert_eq!(back.find(FP).unwrap().title, "Vigilance");
    assert!(back.find(FP2).is_none());
}

#[test]
fn no_file_yet_is_an_empty_library() {
    let (lib, note) = Library::load(&tmp("none").join("library.json"), &tmp("root"));
    assert!(lib.entries.is_empty() && note.is_none());
}

#[test]
fn upsert_replaces_the_entry_with_the_same_fingerprint() {
    let root = tmp("root");
    let mut lib = Library::default();
    lib.upsert(entry(&export(&root, "A"), FP));
    let mut again = entry(&export(&root, "A"), FP);
    again.added = 2;
    lib.upsert(again);
    assert_eq!(lib.entries.len(), 1);
    assert_eq!(lib.entries[0].added, 2);
    lib.upsert(entry(&export(&root, "B"), FP2));
    assert_eq!(lib.entries.len(), 2);
    assert!(lib.remove(FP[..12].as_ref()));
    assert_eq!(lib.entries.len(), 1);
    assert!(!lib.remove("missing"));
}

#[test]
fn a_corrupt_file_is_kept_aside_and_the_library_starts_empty() {
    let state = tmp("state");
    let file = state.join("library.json");
    std::fs::write(&file, b"{ not json").unwrap();
    let (lib, note) = Library::load(&file, &tmp("root"));
    assert!(lib.entries.is_empty());
    assert!(note.is_some());
    assert!(!file.exists(), "the corrupt file is moved aside");
    let kept: Vec<_> = std::fs::read_dir(&state).unwrap().flatten().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read(kept[0].path()).unwrap(), b"{ not json");
}

#[test]
fn entries_pointing_outside_the_export_root_are_dropped() {
    // hostile or stale library file: only exports inside the root survive
    let root = tmp("root");
    let outside = tmp("outside");
    let state = tmp("state");
    let file = state.join("library.json");
    let good = export(&root, "Good");
    let elsewhere = export(&outside, "Elsewhere");
    std::os::unix::fs::symlink(&elsewhere, root.join("Link")).unwrap();
    let missing = root.join("Gone");
    let dotdot = root
        .join("..")
        .join(outside.file_name().unwrap())
        .join("Elsewhere");
    let mut lib = Library::default();
    for (i, dir) in [
        &good,
        &elsewhere,
        &root.join("Link"),
        &missing,
        &dotdot,
        &root,
        &PathBuf::from("/"),
    ]
    .into_iter()
    .enumerate()
    {
        let fp = format!("{i:0>64}");
        lib.upsert(entry(dir, &fp));
    }
    lib.save(&file).unwrap();
    let (back, _) = Library::load(&file, &root);
    let kept: Vec<_> = back.entries.iter().map(|e| e.out_dir.clone()).collect();
    assert_eq!(
        kept,
        vec![good.canonicalize().unwrap()],
        "only the export inside the root"
    );
}

#[test]
fn playable_movies_come_from_the_export_folder_not_the_file() {
    let root = tmp("root");
    let dir = export(&root, "Vigilance");
    let mut e = entry(&dir, FP);
    // a forged label must not lead anywhere outside the export's movie folder
    e.movies.push(StoredMovie {
        label: "../../../../etc/passwd".into(),
        ..e.movies[0].clone()
    });
    e.movies.push(StoredMovie {
        rel_dir: "../..".into(),
        ..e.movies[0].clone()
    });
    let found = e.movie_files();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "Vigilance_1");
    assert_eq!(
        found[0].1,
        dir.join("movie")
            .join("Vigilance_1.dxr")
            .canonicalize()
            .unwrap()
    );
    // a symlink in the movie folder that points out is not a movie
    std::fs::remove_file(dir.join("movie/Vigilance_1.dxr")).unwrap();
    let outside = tmp("out");
    std::fs::write(outside.join("secret.dxr"), b"x").unwrap();
    std::os::unix::fs::symlink(
        outside.join("secret.dxr"),
        dir.join("movie/Vigilance_1.dxr"),
    )
    .unwrap();
    assert!(e.movie_files().is_empty());
}

#[test]
fn a_moved_source_is_reported_not_dropped() {
    let root = tmp("root");
    let e = entry(&export(&root, "Vigilance"), FP);
    assert!(!e.source_exists());
}

#[test]
fn the_fingerprint_covers_the_linked_files_found_with_the_input() {
    use revival_app::library::fingerprint_with_links;
    let plain = fingerprint(b"XFIR", None);
    // no linked files: the same as before linked files were considered
    assert_eq!(fingerprint_with_links(b"XFIR", None, &[]), plain);
    let a = fingerprint_with_links(b"XFIR", None, &[("DATA/x.aif".into(), 10)]);
    let b = fingerprint_with_links(b"XFIR", None, &[("DATA/x.aif".into(), 11)]);
    let c = fingerprint_with_links(b"XFIR", None, &[("DATA/y.aif".into(), 10)]);
    assert!(a != plain && a != b && a != c && b != c);
    // a name cannot be shifted into the size to collide
    let d = fingerprint_with_links(b"XFIR", None, &[("DATA/x.aif1".into(), 0)]);
    assert_ne!(a, d);
}

#[test]
fn a_disc_image_is_fingerprinted_by_streaming_its_bytes() {
    use revival_app::library::fingerprint_file;
    let dir = tmp("fpfile");
    let a = dir.join("a.iso");
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&a, &data).unwrap();
    // the same as fingerprinting the bytes in memory
    assert_eq!(
        fingerprint_file(&a, None).unwrap(),
        fingerprint(&data, None)
    );
    assert_ne!(
        fingerprint_file(&a, Some("big5")).unwrap(),
        fingerprint_file(&a, None).unwrap()
    );
    assert!(fingerprint_file(&dir.join("missing.iso"), None).is_err());
}

#[test]
fn a_folder_fingerprint_changes_when_a_movie_changes_at_the_same_size() {
    use revival_app::library::fingerprint_folder;
    // two movie files that differ in content but not in size
    let make = |tag: &str, byte: u8| {
        let root = tmp(tag);
        let mut m = b"RIFX\0\0\0\0MV93".to_vec();
        m.extend(std::iter::repeat_n(byte, 64));
        std::fs::write(root.join("Main.dir"), m).unwrap();
        root
    };
    let (a, b) = (make("ffa", 1), make("ffb", 2));
    let fa = fingerprint_folder(&a, None).unwrap();
    assert_eq!(fa, fingerprint_folder(&a, None).unwrap(), "stable");
    assert_ne!(
        fa,
        fingerprint_folder(&b, None).unwrap(),
        "content, not only size"
    );
    assert_ne!(
        fa,
        fingerprint_folder(&a, Some("big5")).unwrap(),
        "encoding"
    );
}

#[test]
fn entries_saved_before_controls_existed_still_load() {
    let root = tmp("oldjson");
    let state = tmp("oldstate");
    let dir = export(&root, "Old");
    let json = format!(
        "{{\"entries\":[{{\"id\":\"aaaaaaaaaaaa\",\"fingerprint\":\"{FP}\",\"encoding\":null,\"source\":\"/x\",\"title\":\"Old\",\"out_dir\":{:?},\"added\":1,\"incomplete\":0,\"lingo_available\":true,\"viewer\":true,\"movies\":[{{\"label\":\"Old_1\",\"rel_dir\":\"\",\"exported\":1,\"unsupported\":0,\"skipped\":0,\"failed\":0,\"lingo\":\"0\",\"error\":null}}]}}]}}",
        dir.to_string_lossy()
    );
    std::fs::write(state.join("library.json"), json).unwrap();
    let (lib, note) = Library::load(&state.join("library.json"), &root);
    assert!(note.is_none(), "{note:?}");
    assert_eq!(lib.entries.len(), 1);
    assert_eq!(lib.entries[0].movies[0].controls, None);
}

fn movie(dir: &Path, name: &str, byte: u8) -> PathBuf {
    let mut m = b"RIFX\0\0\0\0MV93".to_vec();
    m.extend(std::iter::repeat_n(byte, 64));
    let p = dir.join(name);
    std::fs::write(&p, m).unwrap();
    p
}

#[test]
fn the_same_movie_in_another_wrapper_has_the_same_content_key() {
    use revival_app::library::content_key;
    use revival_core::pipeline::{Source, open_source};
    // the movie given alone, and a folder (under another name) holding it
    let a = tmp("cka");
    let alone = movie(&a, "Work.dir", 7);
    let b = tmp("ckb");
    std::fs::create_dir(b.join("Some CD")).unwrap();
    std::fs::copy(&alone, b.join("Some CD").join("Renamed.dir")).unwrap();
    let file = open_source(&alone).unwrap();
    assert!(matches!(file, Source::File(_)));
    let folder = open_source(&b.join("Some CD")).unwrap();
    assert!(matches!(folder, Source::Folder(_)));
    let ka = content_key(&file, None).unwrap();
    assert_eq!(
        ka,
        content_key(&folder, None).unwrap(),
        "same movie, same key"
    );
    // a different movie, or another encoding, is another key
    let c = tmp("ckc");
    let other = open_source(&movie(&c, "Work.dir", 8)).unwrap();
    assert_ne!(ka, content_key(&other, None).unwrap(), "content");
    assert_ne!(ka, content_key(&file, Some("big5")).unwrap(), "encoding");
}

#[test]
fn a_library_finds_an_entry_by_content_key() {
    let root = tmp("ckfind");
    let mut lib = Library::default();
    let mut e = entry(&export(&root, "Work"), FP);
    e.content = Some("k1".into());
    lib.upsert(e);
    assert_eq!(
        lib.find_content("k1").map(|e| e.fingerprint.as_str()),
        Some(FP)
    );
    assert!(lib.find_content("k2").is_none());
    assert!(
        lib.find_content("").is_none(),
        "an empty key matches nothing"
    );
}

#[test]
fn an_input_inside_an_export_folder_belongs_to_that_entry() {
    let root = tmp("owner");
    let mut lib = Library::default();
    let dir = export(&root, "Vigilance 1.0");
    lib.upsert(entry(&dir, FP));
    assert_eq!(lib.owner_of(&dir).map(|e| e.fingerprint.as_str()), Some(FP));
    assert!(
        lib.owner_of(&dir.join("movie")).is_some(),
        "a folder inside it"
    );
    // a sibling whose name only starts the same is not inside it
    let sibling = export(&root, "Vigilance 1.0 (2)");
    assert!(lib.owner_of(&sibling).is_none());
    assert!(lib.owner_of(&root).is_none(), "the parent is not inside it");
    // a link that leads into the export counts as inside it
    let elsewhere = tmp("ownerlink");
    std::os::unix::fs::symlink(&dir, elsewhere.join("link")).unwrap();
    assert!(lib.owner_of(&elsewhere.join("link")).is_some());
    assert!(lib.owner_of(Path::new("/does/not/exist")).is_none());
}

#[test]
fn le_papillon_as_stuffit_and_as_its_projector_is_one_work() {
    use revival_app::library::content_key;
    use revival_core::pipeline::open_source;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Multilingue");
    let (sit, osx) = (dir.join("Le_Papillon.sit"), dir.join("Le_Papillon.osx"));
    let required = std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() == Ok("1");
    if !sit.is_file() || !osx.is_file() {
        assert!(!required, "samples/Multilingue is missing");
        return;
    }
    let archive = open_source(&sit).unwrap();
    let projector = open_source(&osx).unwrap();
    assert_eq!(
        content_key(&archive, None).unwrap(),
        content_key(&projector, None).unwrap()
    );
}

#[test]
fn an_export_made_without_the_bundled_tools_is_outdated() {
    let root = tmp("outdated");
    let dir = export(&root, "Work");
    let mut e = entry(&dir, FP);
    assert!(!e.made_without_tools(), "no manifest, nothing known");
    std::fs::write(dir.join("manifest.csv"), "a.mov,failed,some other reason\n").unwrap();
    assert!(!e.made_without_tools());
    std::fs::write(
        dir.join("manifest.csv"),
        "a.mov,failed,video not converted: ffmpeg was not found\n",
    )
    .unwrap();
    assert!(e.made_without_tools());
    std::fs::remove_file(dir.join("manifest.csv")).unwrap();
    e.movies[0].lingo = "failed: ProjectorRays: dyld: Symbol not found".into();
    assert!(e.made_without_tools(), "a tool built for a newer macOS");
    e.movies[0].lingo = "failed: not a movie".into();
    assert!(!e.made_without_tools(), "a real failure would only repeat");
    e.lingo_available = false;
    assert!(e.made_without_tools());
    // a folder name that leads elsewhere is not read
    let mut evil = entry(&dir, FP);
    let outside = tmp("outdatedx");
    std::fs::write(outside.join("manifest.csv"), "ffmpeg was not found").unwrap();
    evil.movies[0].rel_dir = outside.to_string_lossy().into_owned();
    assert!(!evil.made_without_tools());
}
