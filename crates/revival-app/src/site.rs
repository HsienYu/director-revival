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
/// Our change to dirplayer, shipped with the site as GPL-3.0 asks.
const DIRPLAYER_PATCH: &str = include_str!("../../../patches/dirplayer/0001-page-scale-mode.patch");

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
        std::fs::write(scratch.join("index.html"), index_html(title, &links))?;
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
        std::fs::write(scratch.join("dirplayer-changes.patch"), DIRPLAYER_PATCH)?;
        std::fs::write(
            scratch.join("NOTICE.txt"),
            format!(
                "The player in vendor/dirplayer-polyfill.js is dirplayer-rs, licensed under the\n\
GNU General Public License version 3 (LICENSE-dirplayer.txt).\n\
Source: {DIRPLAYER_SOURCE}\nCommit: {DIRPLAYER_COMMIT}\n\
It was built from that commit with scripts/build_dirplayer.sh of Director Revival, with one\n\
change, included here as dirplayer-changes.patch (Fit, Fill and 1:1 set by the page).\n\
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
