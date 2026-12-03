#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The static site: a folder that plays an export's movies from any web
//! server, with dirplayer's licence and source alongside.

use revival_app::site::{Assets, DIRPLAYER_COMMIT, SiteMovie, build};
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-site-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}

fn assets() -> Assets<'static> {
    Assets {
        polyfill: b"/* polyfill */",
        license: b"GNU GENERAL PUBLIC LICENSE Version 3",
    }
}

fn movie(dir: &Path, label: &str, file: &str) -> SiteMovie {
    std::fs::create_dir_all(dir.join("movie")).unwrap();
    let path = dir.join("movie").join(file);
    std::fs::write(&path, b"XFIRmovie").unwrap();
    SiteMovie {
        label: label.into(),
        file: path,
        stage: Some((800, 600)),
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

#[test]
fn the_site_has_a_page_a_player_the_movie_and_the_licence() {
    let out = tmp("a");
    let m = movie(&out, "Vigilance 1.0_1", "Vigilance 1.0_1.dxr");
    let site = build(&out, "Vigilance 1.0", &[m], &assets()).unwrap();
    assert_eq!(site, out.join("site"));
    for f in [
        "index.html",
        "play.html",
        "player.css",
        "site.css",
        "player-site.js",
        "vendor/dirplayer-polyfill.js",
        "vendor/xtra-registry.json",
        "LICENSE-dirplayer.txt",
        "NOTICE.txt",
        "README.txt",
    ] {
        assert!(site.join(f).is_file(), "{f}");
    }
    let movies: Vec<_> = std::fs::read_dir(site.join("movie"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(movies.len(), 1);
    assert_eq!(std::fs::read(movies[0].path()).unwrap(), b"XFIRmovie");
    let index = read(&site.join("index.html"));
    assert!(
        index.contains("play.html#movie=movie/"),
        "relative play link: {index}"
    );
    assert!(index.contains("&amp;stage=800x600"));
    assert!(
        !index.contains("http:") && !index.contains("file:"),
        "no absolute URLs"
    );
    let notice = read(&site.join("NOTICE.txt"));
    assert!(
        notice.contains(DIRPLAYER_COMMIT)
            && notice.contains("https://github.com/igorlira/dirplayer-rs")
    );
    assert!(
        read(&site.join("README.txt")).contains("file://"),
        "explains it needs a web server"
    );
}

#[test]
fn the_dirplayer_commit_matches_the_build_script() {
    let script = include_str!("../../../scripts/build_dirplayer.sh");
    assert!(script.contains(DIRPLAYER_COMMIT));
}

#[test]
fn hostile_titles_and_labels_are_escaped_and_made_safe() {
    let out = tmp("b");
    let m = movie(&out, "../../<img src=x onerror=alert(1)>", "evil.dxr");
    let site = build(
        &out,
        "<script>alert(1)</script> & \"quotes\"",
        &[m],
        &assets(),
    )
    .unwrap();
    let index = read(&site.join("index.html"));
    assert!(!index.contains("<script>alert"), "{index}");
    assert!(!index.contains("<img"), "{index}");
    assert!(index.contains("&lt;script&gt;"));
    for f in std::fs::read_dir(site.join("movie")).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        assert!(!name.contains('/') && !name.starts_with('.'), "{name}");
        assert!(name.ends_with(".dxr"));
    }
    assert!(!out.parent().unwrap().join("<img").exists());
}

#[test]
fn building_again_replaces_the_site_without_duplicates() {
    let out = tmp("c");
    let m = movie(&out, "A_1", "A_1.dir");
    build(&out, "A", std::slice::from_ref(&m), &assets()).unwrap();
    std::fs::write(out.join("site/stale.txt"), b"old").unwrap();
    build(&out, "A", &[m], &assets()).unwrap();
    assert!(!out.join("site/stale.txt").exists(), "replaced, not merged");
    assert_eq!(
        std::fs::read_dir(out.join("site/movie")).unwrap().count(),
        1
    );
    let names: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(
        names
            .iter()
            .all(|n| !n.to_string_lossy().starts_with(".site")),
        "no scratch left: {names:?}"
    );
}

#[test]
fn only_movie_files_inside_the_export_are_copied() {
    let out = tmp("d");
    let outside = tmp("e");
    std::fs::write(outside.join("secret.dxr"), b"secret").unwrap();
    let forged = SiteMovie {
        label: "x".into(),
        file: outside.join("secret.dxr"),
        stage: None,
    };
    assert!(build(&out, "A", &[forged], &assets()).is_err());
    assert!(!out.join("site").exists());
}

#[test]
fn the_site_player_accepts_only_relative_movie_paths() {
    let js = include_str!("../site/player-site.js");
    assert!(
        js.contains("set_glyph_preference(\"outline\")"),
        "keeps the PFR fix"
    );
    assert!(!js.contains("__TAURI__"), "no app bridge on the web");
    let html = include_str!("../site/play.html");
    assert!(html.contains("Content-Security-Policy"));
}

/// Manual check: `REVIVAL_SITE_MOVIE=<movie> REVIVAL_SITE_OUT=<empty dir>
/// cargo test -p revival-app --test site real_site -- --ignored` builds a
/// site with the real player, to serve and open in a browser.
#[test]
#[ignore]
fn real_site() {
    let movie_path = PathBuf::from(std::env::var("REVIVAL_SITE_MOVIE").unwrap());
    let out = PathBuf::from(std::env::var("REVIVAL_SITE_OUT").unwrap());
    std::fs::create_dir_all(out.join("movie")).unwrap();
    let file = out.join("movie").join(movie_path.file_name().unwrap());
    std::fs::copy(&movie_path, &file).unwrap();
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/vendor");
    let polyfill = std::fs::read(ui.join("dirplayer-polyfill.js")).unwrap();
    let license = std::fs::read(ui.join("LICENSE-dirplayer")).unwrap();
    let assets = Assets {
        polyfill: &polyfill,
        license: &license,
    };
    let m = SiteMovie {
        label: "Vigilance".into(),
        file,
        stage: Some((800, 600)),
    };
    let site = build(&out, "Vigilance 1.0", &[m], &assets).unwrap();
    eprintln!("site at {}", site.display());
    // optionally serve it with the app's preview server for a while
    if let Ok(secs) = std::env::var("REVIVAL_SITE_HOLD") {
        let port = revival_app::preview::start(&site).unwrap();
        eprintln!("preview at http://127.0.0.1:{port}/");
        std::thread::sleep(std::time::Duration::from_secs(secs.parse().unwrap()));
    }
}

#[test]
fn every_dirplayer_patch_ships_with_the_site() {
    // publishing the site distributes a modified GPL-3.0 program: all of
    // our changes go with it, in order
    let out = tmp("patches");
    let m = movie(&out, "A_1", "A_1.dir");
    let site = build(&out, "A", &[m], &assets()).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../patches/dirplayer");
    let mut ours: Vec<String> = std::fs::read_dir(&repo)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".patch"))
        .collect();
    ours.sort();
    assert!(ours.len() >= 2, "{ours:?}");
    for name in &ours {
        let shipped = std::fs::read(site.join("dirplayer-patches").join(name)).unwrap();
        assert_eq!(shipped, std::fs::read(repo.join(name)).unwrap(), "{name}");
    }
    let notice = read(&site.join("NOTICE.txt"));
    assert!(notice.contains("dirplayer-patches/"), "{notice}");
}

/// An export's play/ layout: two movies, a video, links.json, and a file
/// that links.json does not list.
fn play_layout(out: &Path) -> PathBuf {
    let play = out.join("play");
    std::fs::create_dir_all(play.join("DATA/VIDEOS")).unwrap();
    std::fs::write(play.join("Menu.dir"), b"XFIRmenu").unwrap();
    std::fs::write(play.join("Papillon.dir"), b"XFIRpapillon").unwrap();
    std::fs::write(play.join("DATA/VIDEOS/a.mp4"), b"mp4").unwrap();
    std::fs::write(play.join("private.txt"), b"not listed").unwrap();
    std::fs::write(
        play.join("links.json"),
        r#"{ "start": "Menu.dir", "movies": ["Menu.dir", "Papillon.dir"],
             "links": { "data/videos/a.mov": { "url": "DATA/VIDEOS/a.mp4", "kind": "video" },
                        "evil": { "url": "../site/index.html", "kind": "video" } } }"#,
    )
    .unwrap();
    play
}

#[test]
fn a_playable_layout_goes_into_the_site_and_plays_from_its_start() {
    use revival_app::site::build_with_play;
    let out = tmp("play");
    let m = movie(&out, "Menu", "Menu.dir");
    let play = play_layout(&out);
    let site = build_with_play(&out, "Le Papillon", &[m], Some(&play), &assets()).unwrap();
    for f in [
        "play/Menu.dir",
        "play/Papillon.dir",
        "play/DATA/VIDEOS/a.mp4",
        "play/links.json",
        "player-media.js",
    ] {
        assert!(site.join(f).is_file(), "{f}");
    }
    assert!(
        !site.join("play/private.txt").exists(),
        "only what links.json lists"
    );
    let index = read(&site.join("index.html"));
    assert!(index.contains("play.html#movie=play/Menu.dir"), "{index}");
    let html = read(&site.join("play.html"));
    assert!(
        html.contains("player-media.js"),
        "video and sound on the site too"
    );
}

#[test]
fn without_a_playable_layout_the_site_is_as_before() {
    use revival_app::site::build_with_play;
    let out = tmp("noplay");
    let m = movie(&out, "A_1", "A_1.dir");
    let site = build_with_play(&out, "A", &[m], None, &assets()).unwrap();
    assert!(!site.join("play").exists());
    assert!(read(&site.join("index.html")).contains("play.html#movie=movie/"));
}

#[test]
fn the_site_player_takes_movies_from_play_and_resolves_media_from_there() {
    let js = include_str!("../site/player-site.js");
    assert!(
        js.contains("(movie|play)\\/"),
        "the start movie lives in play/"
    );
    let media = include_str!("../ui/player-media.js");
    assert!(
        media.contains("new URL(movieUrl, location.href)"),
        "relative movie URLs on the site"
    );
}

/// Manual check: `REVIVAL_SITE_EXPORT=<a project export with play/>
/// REVIVAL_SITE_HOLD=<seconds> cargo test -p revival-app --test site
/// real_project_site -- --ignored --nocapture` builds that export's site
/// with the real player and serves it with the preview server.
#[test]
#[ignore]
fn real_project_site() {
    let export = PathBuf::from(std::env::var("REVIVAL_SITE_EXPORT").unwrap());
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/vendor");
    let polyfill = std::fs::read(ui.join("dirplayer-polyfill.js")).unwrap();
    let license = std::fs::read(ui.join("LICENSE-dirplayer")).unwrap();
    let assets = Assets {
        polyfill: &polyfill,
        license: &license,
    };
    let play = export.join("play");
    let site =
        revival_app::site::build_with_play(&export, "Le Papillon", &[], Some(&play), &assets)
            .unwrap();
    let port = revival_app::preview::start(&site).unwrap();
    eprintln!("preview at http://127.0.0.1:{port}/");
    let secs: u64 = std::env::var("REVIVAL_SITE_HOLD")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    std::thread::sleep(std::time::Duration::from_secs(secs));
}
