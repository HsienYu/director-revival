#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Local preview server for an exported site: 127.0.0.1 only, GET only,
//! files inside the site folder only.

use revival_app::preview::{handle, start};
use std::io::{Read, Write};
use std::path::PathBuf;

fn site(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "revival-preview-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(d.join("site/movie")).unwrap();
    std::fs::write(d.join("site/index.html"), b"<!doctype html>index").unwrap();
    std::fs::write(d.join("site/player-site.js"), b"// js").unwrap();
    std::fs::write(d.join("site/movie/movie-1.dxr"), b"XFIR").unwrap();
    std::fs::write(d.join("secret.txt"), b"secret").unwrap();
    d.canonicalize().unwrap().join("site")
}

fn req(path: &str, host: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes()
}

const HOST: &str = "127.0.0.1:4242";

fn status(resp: &[u8]) -> u16 {
    String::from_utf8_lossy(resp)
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn files_in_the_site_are_served_with_their_type() {
    let root = site("a");
    let r = handle(&req("/", HOST), &root, HOST);
    assert_eq!(status(&r), 200);
    let text = String::from_utf8_lossy(&r);
    assert!(text.contains("Content-Type: text/html") && text.ends_with("index"));
    let r = handle(&req("/player-site.js?x=1", HOST), &root, HOST);
    assert!(String::from_utf8_lossy(&r).contains("Content-Type: text/javascript"));
    let r = handle(&req("/movie/movie-1.dxr", HOST), &root, HOST);
    assert_eq!(status(&r), 200);
    assert!(String::from_utf8_lossy(&r).contains("X-Content-Type-Options: nosniff"));
}

#[test]
fn nothing_outside_the_site_is_reachable() {
    let root = site("b");
    std::os::unix::fs::symlink(
        root.parent().unwrap().join("secret.txt"),
        root.join("link.txt"),
    )
    .unwrap();
    for p in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/movie/..%2f..%2fsecret.txt",
        "/link.txt",
        "//etc/passwd",
        "/movie",
        "/missing.html",
        "http://evil/index.html",
    ] {
        let r = handle(&req(p, HOST), &root, HOST);
        assert_eq!(status(&r), 404, "{p}");
        assert!(!String::from_utf8_lossy(&r).contains("secret"), "{p}");
    }
}

#[test]
fn other_hosts_and_methods_are_refused() {
    let root = site("c");
    // a web page using DNS rebinding arrives with its own host name
    assert_eq!(
        status(&handle(&req("/", "evil.example:4242"), &root, HOST)),
        421
    );
    assert_eq!(
        status(&handle(&req("/", "localhost:9999"), &root, HOST)),
        421
    );
    let post = b"POST / HTTP/1.1\r\nHost: 127.0.0.1:4242\r\n\r\n";
    assert_eq!(status(&handle(post, &root, HOST)), 405);
    assert_eq!(status(&handle(b"garbage", &root, HOST)), 400);
}

#[test]
fn the_server_listens_on_loopback_and_serves_the_site() {
    let root = site("d");
    let port = start(&root).unwrap();
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(&req("/index.html", &format!("127.0.0.1:{port}")))
        .unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    assert_eq!(status(&out), 200);
    // the same site again reuses the running server
    assert_eq!(start(&root).unwrap(), port);
}

#[test]
fn media_and_movies_are_served_with_their_types() {
    let root = site("types");
    std::fs::write(root.join("a.mp4"), b"mp4").unwrap();
    std::fs::write(root.join("s.wav"), b"RIFF").unwrap();
    std::fs::write(root.join("links.json"), b"{}").unwrap();
    for (path, kind) in [
        ("/a.mp4", "video/mp4"),
        ("/s.wav", "audio/wav"),
        ("/movie/movie-1.dxr", "application/x-director"),
        ("/links.json", "application/json"),
    ] {
        let r = String::from_utf8_lossy(&handle(&req(path, HOST), &root, HOST)).into_owned();
        assert!(
            r.contains(&format!("Content-Type: {kind}")),
            "{path}: {}",
            r.lines()
                .find(|l| l.starts_with("Content-Type"))
                .unwrap_or("")
        );
    }
}
