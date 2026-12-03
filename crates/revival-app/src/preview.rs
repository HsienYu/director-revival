//! Local preview of an exported static site. Browsers refuse to let the
//! player load a movie from `file://`, so the app serves the site itself:
//! bound to 127.0.0.1 on a free port, GET only, files strictly inside the
//! site folder, and only for requests addressed to that exact host and port
//! (a web page using DNS rebinding arrives with another Host). One server
//! per site per run of the app; it stops when the app quits.

use crate::places::decode_segment;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

fn content_type(p: &Path) -> &'static str {
    match p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

/// The file a request path names, if it is a regular file strictly inside
/// `root` once every symlink is resolved.
fn resolve(root: &Path, target: &str) -> Option<PathBuf> {
    let path = target.split(['?', '#']).next()?;
    let rest = path.strip_prefix('/')?;
    let root = root.canonicalize().ok()?;
    let mut p = root.clone();
    if rest.is_empty() {
        p.push("index.html");
    } else {
        for seg in rest.split('/') {
            p.push(decode_segment(seg)?);
        }
    }
    let real = p.canonicalize().ok()?;
    (real.starts_with(&root) && std::fs::metadata(&real).ok()?.is_file()).then_some(real)
}

fn response(status: u16, reason: &str, kind: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// Answer one raw HTTP request for the site at `root`, accepting only the
/// Host `expected_host`.
pub fn handle(request: &[u8], root: &Path, expected_host: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(request);
    let mut lines = text.split("\r\n");
    let mut parts = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return response(400, "Bad Request", "text/plain", b"bad request");
    };
    if !version.starts_with("HTTP/1.") {
        return response(400, "Bad Request", "text/plain", b"bad request");
    }
    let host = lines.take_while(|l| !l.is_empty()).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("host")
            .then(|| v.trim().to_owned())
    });
    if host.as_deref() != Some(expected_host) {
        return response(421, "Misdirected Request", "text/plain", b"wrong host");
    }
    if method != "GET" {
        return response(405, "Method Not Allowed", "text/plain", b"GET only");
    }
    match resolve(root, target).and_then(|p| std::fs::read(&p).ok().map(|b| (p, b))) {
        Some((p, body)) => response(200, "OK", content_type(&p), &body),
        None => response(404, "Not Found", "text/plain", b"not found"),
    }
}

fn servers() -> &'static Mutex<HashMap<PathBuf, u16>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, u16>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Serve the site at `root` on 127.0.0.1 and return the port; a site that is
/// already being served keeps its server.
pub fn start(root: &Path) -> std::io::Result<u16> {
    let root = root.canonicalize()?;
    let mut map = servers()
        .lock()
        .map_err(|_| std::io::Error::other("preview servers poisoned"))?;
    if let Some(port) = map.get(&root) {
        return Ok(*port);
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let host = format!("127.0.0.1:{port}");
    let served = root.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (root, host) = (served.clone(), host.clone());
            std::thread::spawn(move || serve_one(stream, &root, &host));
        }
    });
    map.insert(root, port);
    Ok(port)
}

fn serve_one(mut stream: std::net::TcpStream, root: &Path, host: &str) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    // read the request head only (GET has no body), at most 16 KiB
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let _ = stream.write_all(&handle(&buf, root, host));
}
