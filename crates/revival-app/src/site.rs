//! Static site for an export: `<export>/site/` plays the export's movies from
//! any web server (not from `file://`, where dirplayer cannot load a movie).
//! It carries dirplayer-rs (GPL-3.0) with its licence and a notice naming the
//! exact source, since hosting the site distributes it.

use crate::places;
use std::path::{Path, PathBuf};

/// The dirplayer-rs commit built by `scripts/build_dirplayer.sh`.
pub const DIRPLAYER_COMMIT: &str = "68376fbb4494a6bbad4c70081ecdcb99814a74c9";
pub const DIRPLAYER_SOURCE: &str = "https://github.com/igorlira/dirplayer-rs";

const PLAY_HTML: &str = include_str!("../site/play.html");
const PLAYER_JS: &str = include_str!("../site/player-site.js");
const PLAYER_CSS: &str = include_str!("../ui/player.css");
const SITE_CSS: &str = include_str!("../site/site.css");
const PLAYER_MEDIA: &str = include_str!("../ui/player-media.js");
/// Our change to dirplayer, shipped with the site as GPL-3.0 asks.
/// Our changes to dirplayer, applied in order on the pinned commit; they
/// ship with the site as GPL-3.0 asks (a test checks none is missing).
const DIRPLAYER_PATCHES: &[(&str, &str)] = &[
    (
        "0001-page-scale-mode.patch",
        include_str!("../../../patches/dirplayer/0001-page-scale-mode.patch"),
    ),
    (
        "0002-quicktime-video.patch",
        include_str!("../../../patches/dirplayer/0002-quicktime-video.patch"),
    ),
    (
        "0003-castlib-unknown-name-void.patch",
        include_str!("../../../patches/dirplayer/0003-castlib-unknown-name-void.patch"),
    ),
    (
        "0004-linked-sounds.patch",
        include_str!("../../../patches/dirplayer/0004-linked-sounds.patch"),
    ),
    (
        "0005-sound-playlist-loops.patch",
        include_str!("../../../patches/dirplayer/0005-sound-playlist-loops.patch"),
    ),
    (
        "0006-text-fonts.patch",
        include_str!("../../../patches/dirplayer/0006-text-fonts.patch"),
    ),
    (
        "0007-pfr-bitmap-strikes.patch",
        include_str!("../../../patches/dirplayer/0007-pfr-bitmap-strikes.patch"),
    ),
];

/// Files the site needs from the app bundle.
pub struct Assets<'a> {
    pub polyfill: &'a [u8],
    pub license: &'a [u8],
}

/// One movie to put on the site.
pub struct SiteMovie {
    pub label: String,
    /// The movie file; it must lie inside the export.
    pub file: PathBuf,
    pub stage: Option<(u32, u32)>,
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The movie's extension if it is one dirplayer plays, else `dir`.
fn movie_extension(p: &Path) -> &'static str {
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    ["dir", "dxr", "dcr", "cst", "cxt", "cct"]
        .into_iter()
        .find(|e| *e == ext)
        .unwrap_or("dir")
}

fn index_html(title: &str, links: &[(String, String)]) -> String {
    let mut items = String::new();
    for (label, href) in links {
        items.push_str(&format!(
            "  <li><a href=\"{}\">{}</a></li>\n",
            escape(href),
            escape(label)
        ));
    }
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{t}</title>\n<style>\n\
body {{ margin: 0; padding: 32px 16px; background: #111; color: #ddd; font: 15px -apple-system, BlinkMacSystemFont, sans-serif; }}\n\
main {{ max-width: 640px; margin: 0 auto; }}\n\
a {{ color: #f0a58f; }} li {{ margin: 8px 0; }} .note {{ color: #999; font-size: 13px; }}\n\
</style>\n</head>\n<body>\n<main>\n<h1>{t}</h1>\n<ul>\n{items}</ul>\n\
<p class=\"note\">Plays in the browser with dirplayer-rs (GPL-3.0; see NOTICE.txt). \
If a movie does not start, this folder must be served by a web server; see README.txt.</p>\n\
</main>\n</body>\n</html>\n",
        t = escape(title)
    )
}

const README: &str = "This folder is a static website that plays Director movies in the browser.

Serve it with any web server and open index.html through it, for example:

    python3 -m http.server 8000 --bind 127.0.0.1
    then open http://127.0.0.1:8000/

Opening index.html directly from disk (a file:// address) does not work:
the player cannot load the movie that way.

To publish it, upload the whole folder to any static host. The player is
dirplayer-rs, licensed under GPL-3.0: keep LICENSE-dirplayer.txt and
NOTICE.txt with it. Make sure you have the right to publish the movies.
";

/// Write `<out_dir>/site/` for `movies` (replacing an earlier site in one
/// step) and return its path. Every movie file must resolve inside
/// `out_dir`; movie files are copied under neutral names.
pub fn build(
    out_dir: &Path,
    title: &str,
    movies: &[SiteMovie],
    assets: &Assets,
) -> std::io::Result<PathBuf> {
    build_with_play(out_dir, title, movies, None, assets)
}

/// Percent-encode each segment of a relative path for a URL.
fn encode_rel(rel: &str) -> String {
    rel.split('/')
        .map(|seg| {
            seg.bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Copy the files `play/links.json` lists into `<site>/play/` (hard links
/// where possible) and return the link to the start movie.
fn add_play(play: &Path, dest: &Path) -> std::io::Result<Option<(String, String)>> {
    let allow = crate::places::play_allowlist(play)?;
    let root = play.canonicalize()?;
    for file in &allow {
        let rel = file
            .strip_prefix(&root)
            .map_err(|_| std::io::Error::other("a play file outside play/"))?;
        let to = dest.join(rel);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if std::fs::hard_link(file, &to).is_err() {
            std::fs::copy(file, &to)?;
        }
    }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("links.json"))?)
        .map_err(|e| std::io::Error::other(format!("links.json: {e}")))?;
    let Some(start) = v.get("start").and_then(|s| s.as_str()) else {
        return Ok(None);
    };
    let Ok(start_file) = root.join(start).canonicalize() else {
        return Ok(None);
    };
    if !allow.contains(&start_file) {
        return Ok(None);
    }
    let rel = start_file
        .strip_prefix(&root)
        .map_err(|_| std::io::Error::other("start outside play/"))?
        .to_string_lossy()
        .replace('\\', "/");
    let mut href = format!("play.html#movie=play/{}", encode_rel(&rel));
    if let Some((w, h)) = std::fs::read(&start_file).ok().and_then(|b| {
        revival_core::riff::Movie::parse(&b)
            .ok()
            .and_then(|m| m.stage_size())
    }) {
        href.push_str(&format!("&stage={w}x{h}"));
    }
    Ok(Some(("Play the whole work".to_owned(), href)))
}

/// [`build`], and when the export has a playable layout (`play/`, see
/// `revival_core::play`), carry it into the site with a link that plays the
/// whole work from its start movie, with video and sound.
pub fn build_with_play(
    out_dir: &Path,
    title: &str,
    movies: &[SiteMovie],
    play: Option<&Path>,
    assets: &Assets,
) -> std::io::Result<PathBuf> {
    let root = out_dir.canonicalize()?;
    let site = root.join("site");
    let mut sources = Vec::new();
    for m in movies {
        let real = m.file.canonicalize()?;
        if !real.starts_with(&root) || real.starts_with(&site) || !real.is_file() {
            return Err(std::io::Error::other(format!(
                "{} is not a movie of this export",
                m.file.display()
            )));
        }
        sources.push(real);
    }
    let scratch = (1..10_000u32)
        .map(|n| root.join(format!(".site-new-{n}")))
        .find(|p| std::fs::create_dir(p).is_ok())
        .ok_or_else(|| std::io::Error::other("no free scratch folder for the site"))?;
    let write = || -> std::io::Result<()> {
        std::fs::create_dir(scratch.join("movie"))?;
        std::fs::create_dir(scratch.join("vendor"))?;
        let mut links = Vec::new();
        for (i, (m, src)) in movies.iter().zip(&sources).enumerate() {
            let name = format!("movie-{}.{}", i + 1, movie_extension(src));
            std::fs::copy(src, scratch.join("movie").join(&name))?;
            let mut href = format!("play.html#movie=movie/{name}");
            if let Some((w, h)) = m.stage {
                href.push_str(&format!("&stage={w}x{h}"));
            }
            links.push((m.label.clone(), href));
        }
        if let Some(play) = play
            && let Some(first) = add_play(play, &scratch.join("play"))?
        {
            links.insert(0, first);
        }
        std::fs::write(scratch.join("index.html"), index_html(title, &links))?;
        std::fs::write(scratch.join("player-media.js"), PLAYER_MEDIA)?;
        std::fs::write(scratch.join("play.html"), PLAY_HTML)?;
        std::fs::write(scratch.join("player.css"), PLAYER_CSS)?;
        std::fs::write(scratch.join("site.css"), SITE_CSS)?;
        std::fs::write(scratch.join("player-site.js"), PLAYER_JS)?;
        std::fs::write(
            scratch.join("vendor/dirplayer-polyfill.js"),
            assets.polyfill,
        )?;
        // the polyfill asks for an Xtra registry; none of its Xtras are shipped
        std::fs::write(scratch.join("vendor/xtra-registry.json"), "{}\n")?;
        std::fs::write(scratch.join("LICENSE-dirplayer.txt"), assets.license)?;
        std::fs::create_dir(scratch.join("dirplayer-patches"))?;
        for (name, text) in DIRPLAYER_PATCHES {
            std::fs::write(scratch.join("dirplayer-patches").join(name), text)?;
        }
        std::fs::write(
            scratch.join("NOTICE.txt"),
            format!(
                "The player in vendor/dirplayer-polyfill.js is dirplayer-rs, licensed under the\n\
GNU General Public License version 3 (LICENSE-dirplayer.txt).\n\
Source: {DIRPLAYER_SOURCE}\nCommit: {DIRPLAYER_COMMIT}\n\
It was built from that commit with scripts/build_dirplayer.sh of Director Revival, with\n\
the changes in dirplayer-patches/ applied in order (page-set Fit, Fill and 1:1;\n\
QuickTime video members; castLib of an unknown name gives VOID; linked\n\
sound files; sound playlist loops and start times;\n\
embedded fonts at small sizes, system fonts and Mac Roman text;\n\
PFR bitmap strikes).\n\
\nThe movies in movie/ belong to their authors.\n"
            ),
        )?;
        std::fs::write(scratch.join("README.txt"), README)?;
        Ok(())
    };
    let placed = write().and_then(|()| {
        if site.exists() {
            places::swap_in(&root, &site, &scratch)
        } else {
            std::fs::rename(&scratch, &site)
        }
    });
    if let Err(e) = placed {
        let _ = std::fs::remove_dir_all(&scratch);
        return Err(e);
    }
    Ok(site)
}
