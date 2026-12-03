//! The whole export of one input: every movie in it, its Lingo (through
//! ProjectorRays, when available) and the viewer page. Shared by the CLI
//! and the desktop app.
//!
//! One movie goes straight into the output folder; several go into
//! `<out>/<stem>_<n>/`, with one viewer at the top covering all of them.

use crate::container::{self, Embedded, EmbeddedKind};
use crate::decompiler::Decompiler;
use crate::error::{Error, Result};
use crate::export::{self, Options, Report};
use crate::paths::safe_file_stem;
use crate::text;
use crate::viewer::{self, MovieExport};
use std::path::{Path, PathBuf};

/// What to export, and how.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    pub input: &'a Path,
    pub out_dir: &'a Path,
    pub options: Options,
    /// `None`: no Lingo restoration, and compressed movies cannot be exported.
    pub decompiler: Option<Decompiler>,
    pub viewer: bool,
}

/// What happened to a movie's Lingo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lingo {
    /// No decompiler was given.
    Off,
    /// This many scripts were restored into `lingo/`.
    Restored(usize),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct MovieResult {
    pub label: String,
    /// Folder of this movie's export, and the same relative to the output root.
    pub dir: PathBuf,
    pub rel_dir: String,
    /// The export report, or why the movie could not be exported at all.
    pub outcome: std::result::Result<Report, String>,
    pub lingo: Lingo,
    /// A copy of the extracted movie (`<dir>/movie/<label>.<ext>`), for playing.
    pub movie_file: Option<PathBuf>,
}

impl MovieResult {
    /// Exported without failed members, and Lingo restored if it was attempted.
    pub fn complete(&self) -> bool {
        matches!(&self.outcome, Ok(r) if r.failed == 0) && !matches!(self.lingo, Lingo::Failed(_))
    }
}

#[derive(Debug, Clone)]
pub struct Summary {
    /// The input's name, used as the viewer title.
    pub title: String,
    pub movies: Vec<MovieResult>,
    /// The viewer page, or why there is none.
    pub viewer: std::result::Result<PathBuf, String>,
}

impl Summary {
    /// Movies not fully exported, plus one if a requested viewer failed.
    pub fn failed(&self) -> usize {
        let movies = self.movies.iter().filter(|m| !m.complete()).count();
        let viewer_failed = self.viewer.is_err() && self.movies.iter().any(|m| m.outcome.is_ok());
        movies + usize::from(viewer_failed)
    }
}

/// A temporary directory holding one extracted movie, removed when dropped.
struct TempMovie(PathBuf);

impl TempMovie {
    fn write(name: &str, bytes: &[u8]) -> std::result::Result<(Self, PathBuf), String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("revival-movie-{}-{nanos}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let guard = TempMovie(dir);
        let path = guard.0.join(safe_file_stem(name));
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok((guard, path))
    }
}

impl Drop for TempMovie {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Export one movie: Lingo first (a compressed movie is decompressed by it),
/// then the media. For an uncompressed movie the media are exported even
/// when Lingo restoration fails.
fn export_one(
    label: &str,
    embedded: &Embedded,
    bytes: &[u8],
    dir: &Path,
    req: &Request,
) -> (std::result::Result<Report, String>, Lingo) {
    let run = || -> std::result::Result<(Report, Lingo), (String, Lingo)> {
        std::fs::create_dir_all(dir).map_err(|e| (e.to_string(), Lingo::Off))?;
        let compressed = matches!(
            embedded.kind,
            EmbeddedKind::ShockwaveMovie | EmbeddedKind::ShockwaveCast
        );
        let (_tmp, movie_path) =
            TempMovie::write(&format!("{label}.{}", embedded.kind.extension()), bytes)
                .map_err(|e| (e, Lingo::Off))?;
        let mut decompiled = None;
        let lingo = match &req.decompiler {
            None => Lingo::Off,
            Some(d) => match d.decompile(&movie_path, &dir.join("lingo")) {
                Ok(files) => {
                    // ProjectorRays passes the movie's legacy bytes through; store UTF-8.
                    let encoding = req
                        .options
                        .encoding
                        .unwrap_or_else(|| text::default_encoding(embedded.endian));
                    let mut scripts = 0;
                    for f in files
                        .iter()
                        .filter(|f| f.extension().is_some_and(|x| x == "ls"))
                    {
                        scripts += 1;
                        let raw = std::fs::read(f).map_err(|e| (e.to_string(), Lingo::Off))?;
                        if std::str::from_utf8(&raw).is_err() {
                            std::fs::write(f, text::ensure_utf8(&raw, encoding))
                                .map_err(|e| (e.to_string(), Lingo::Off))?;
                        }
                    }
                    decompiled = files
                        .into_iter()
                        .find(|f| f.extension().is_some_and(|x| x == "dir" || x == "cst"));
                    Lingo::Restored(scripts)
                }
                Err(e) => Lingo::Failed(e.to_string()),
            },
        };
        let media = if compressed {
            match (&lingo, decompiled) {
                (Lingo::Off, _) => {
                    return Err((
                        "compressed Shockwave movie; ProjectorRays is needed to decompress it"
                            .into(),
                        lingo,
                    ));
                }
                (Lingo::Failed(e), _) => {
                    return Err((format!("cannot decompress: {e}"), lingo.clone()));
                }
                (_, None) => {
                    return Err(("ProjectorRays produced no decompressed movie".into(), lingo));
                }
                (_, Some(path)) => {
                    std::fs::read(&path).map_err(|e| (e.to_string(), lingo.clone()))?
                }
            }
        } else {
            bytes.to_vec()
        };
        let report = export::export_movie(&media, dir, &req.options)
            .map_err(|e| (e.to_string(), lingo.clone()))?;
        Ok((report, lingo))
    };
    match run() {
        Ok((report, lingo)) => (Ok(report), lingo),
        Err((msg, lingo)) => (Err(msg), lingo),
    }
}

/// Keep a copy of the extracted movie so it can be played later. Never
/// overwrites; a failure here only means there is nothing to play.
fn save_movie(dir: &Path, label: &str, e: &Embedded, bytes: &[u8]) -> Option<PathBuf> {
    let folder = dir.join("movie");
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join(format!("{}.{}", safe_file_stem(label), e.kind.extension()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    std::io::Write::write_all(&mut f, bytes).ok()?;
    Some(path)
}

/// Export every movie in `req.input`. An error means the input itself could
/// not be read as a Director file; per-movie problems are in the summary.
pub fn export_input(req: &Request) -> Result<Summary> {
    let c = container::open(req.input)?;
    let found = container::movies(&c);
    if found.is_empty() {
        return Err(Error::Unsupported(format!(
            "{}: no Director movie or cast found",
            req.input.display()
        )));
    }
    let title = req
        .input
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let stem = safe_file_stem(&title);
    let mut movies = Vec::new();
    for (i, e) in found.iter().enumerate() {
        let label = format!("{stem}_{}", i + 1);
        let rel_dir = if found.len() == 1 {
            String::new()
        } else {
            label.clone()
        };
        let dir = if rel_dir.is_empty() {
            req.out_dir.to_path_buf()
        } else {
            req.out_dir.join(&rel_dir)
        };
        let (outcome, lingo, movie_file) = match container::extract(&c.data, e) {
            Ok(bytes) => {
                let movie_file = save_movie(&dir, &label, e, &bytes);
                let (outcome, lingo) = export_one(&label, e, &bytes, &dir, req);
                (outcome, lingo, movie_file)
            }
            Err(err) => (Err(err.to_string()), Lingo::Off, None),
        };
        movies.push(MovieResult {
            label,
            dir,
            rel_dir,
            outcome,
            lingo,
            movie_file,
        });
    }
    let exported: Vec<MovieExport> = movies
        .iter()
        .filter_map(|m| {
            let report = m.outcome.as_ref().ok()?.clone();
            Some(MovieExport {
                label: m.label.clone(),
                dir: m.rel_dir.clone(),
                report,
            })
        })
        .collect();
    let viewer = if !req.viewer {
        Err("viewer not requested".to_owned())
    } else if exported.is_empty() {
        Err("no movie was exported".to_owned())
    } else {
        viewer::build(req.out_dir, &title, &exported)
            .map(|()| req.out_dir.join("index.html"))
            .map_err(|e| e.to_string())
    };
    Ok(Summary {
        title,
        movies,
        viewer,
    })
}
