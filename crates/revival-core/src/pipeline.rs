//! The whole export of one input: every movie in it, its Lingo (through
//! ProjectorRays, when available) and the viewer page. Shared by the CLI
//! and the desktop app.
//!
//! One movie goes straight into the output folder; several go into
//! `<out>/<stem>_<n>/`, with one viewer at the top covering all of them.

use crate::archive::Unarchiver;
use crate::container::{self, Embedded, EmbeddedKind};
use crate::decompiler::Decompiler;
use crate::disc::DiscKind;
use crate::error::{Error, Result};
use crate::export::{self, LinkContext, Options, Report};
use crate::legacy;
use crate::paths::safe_file_stem;
use crate::scratch::Scratch;
use crate::text;
use crate::video::VideoConverter;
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
    /// Look for linked files next to the input; `None` only reports them.
    pub linking: Option<Linking>,
}

/// How linked files are found and converted.
#[derive(Debug, Clone, Default)]
pub struct Linking {
    /// Project top folder (a disc or a chosen folder); `None`: the input's
    /// own folder. Linked files are never looked for above it.
    pub root: Option<PathBuf>,
    /// Converts linked video to MP4; `None` leaves it unconverted.
    pub video: Option<VideoConverter>,
}

/// The folder an input lives in (an `.app` bundle's parent), canonical.
fn input_folder(input: &Path) -> Option<PathBuf> {
    input.canonicalize().ok()?.parent().map(Path::to_path_buf)
}

/// Export options for `req`, with the link context for its movies.
fn options_for(req: &Request) -> Options {
    let mut options = req.options.clone();
    if let (Some(l), Some(dir)) = (&req.linking, input_folder(req.input)) {
        options.linked = Some(LinkContext {
            root: l.root.clone().unwrap_or_else(|| dir.clone()),
            movie_dir: dir,
            video: l.video.clone(),
        });
    }
    options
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
    /// The inputs its Lingo reacts to (when Lingo was restored); also
    /// written to `<dir>/controls.json`.
    pub controls: Option<crate::controls::Controls>,
    /// Xtras and linked media it uses and whether the player supports them;
    /// also written to `<dir>/compat.json`.
    pub compat: Option<crate::compat::Report>,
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
        let report = export::export_movie(&media, dir, &options_for(req))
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
fn save_movie(dir: &Path, file_name: &str, bytes: &[u8]) -> Option<PathBuf> {
    let folder = dir.join("movie");
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join(safe_file_stem(file_name));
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
        let (outcome, lingo, movie_file, controls, compat) = match container::extract(&c.data, e) {
            Ok(bytes) => {
                let movie_file =
                    save_movie(&dir, &format!("{label}.{}", e.kind.extension()), &bytes);
                let (outcome, lingo) = export_one(&label, e, &bytes, &dir, req);
                let controls = controls_for(&dir, &lingo, &bytes);
                let compat = compat_for(&dir, &lingo, &bytes, &outcome);
                (outcome, lingo, movie_file, controls, compat)
            }
            Err(err) => (Err(err.to_string()), Lingo::Off, None, None, None),
        };
        movies.push(MovieResult {
            label,
            dir,
            rel_dir,
            outcome,
            lingo,
            movie_file,
            controls,
            compat,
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

/// The linked files the movies in `input` use that are present next to it:
/// (path relative to the project root, size), sorted, each once. Compressed
/// movies (their member tables are not readable without decompressing) and
/// unreadable inputs contribute nothing.
pub fn linked_files(input: &Path, linking: &Linking) -> Vec<(String, u64)> {
    let Some(dir) = input_folder(input) else {
        return Vec::new();
    };
    let root = linking
        .root
        .clone()
        .and_then(|r| r.canonicalize().ok())
        .unwrap_or_else(|| dir.clone());
    let Ok(c) = container::open(input) else {
        return Vec::new();
    };
    let mut found = std::collections::BTreeMap::new();
    for e in container::movies(&c) {
        let Ok(bytes) = container::extract(&c.data, &e) else {
            continue;
        };
        let Ok(movie) = crate::riff::Movie::parse(&bytes) else {
            continue;
        };
        let Ok(members) = crate::cast::members(&movie) else {
            continue;
        };
        for m in members {
            let Some(recorded) = &m.linked_file else {
                continue;
            };
            if let crate::linked::Resolved::Found(p) = crate::linked::resolve(recorded, &dir, &root)
                && let Ok(rel) = p.strip_prefix(&root)
            {
                let size = std::fs::metadata(&p).map_or(0, |md| md.len());
                found.insert(rel.to_string_lossy().replace('\\', "/"), size);
            }
        }
    }
    found.into_iter().collect()
}

/// What to export from a folder or a mounted disc, and how.
#[derive(Debug, Clone)]
pub struct ProjectRequest<'a> {
    /// The project's top folder.
    pub root: &'a Path,
    /// Name for the viewer and the summary; `None`: the root folder's name.
    pub title: Option<&'a str>,
    pub out_dir: &'a Path,
    pub options: Options,
    pub decompiler: Option<Decompiler>,
    /// Linked files are looked for from each movie's folder up to `root`
    /// (its own `root` is ignored).
    pub linking: Option<Linking>,
}

/// Export the movies [`crate::project::scan`] chooses under `req.root`,
/// each into `<out>/<name>/` (a projector with several movies into
/// `<name>_<n>/`), with one viewer at the top. Playable copies keep the
/// movie's own file name (`Papillon.dir`), since movies open each other by
/// name.
pub fn export_project(req: &ProjectRequest) -> Result<Summary> {
    let project = crate::project::scan(req.root)?;
    let chosen = project.chosen();
    if chosen.is_empty() {
        return Err(Error::Unsupported(format!(
            "{}: no Director movie, cast or projector found",
            req.root.display()
        )));
    }
    let title = req.title.map_or_else(
        || {
            project
                .root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        },
        str::to_owned,
    );
    let linking = req.linking.clone().map(|l| Linking {
        root: Some(project.root.clone()),
        ..l
    });
    let mut used = std::collections::HashSet::new();
    let mut movies = Vec::new();
    let mut playable: Vec<crate::play::PlayMovie> = Vec::new();
    for item in &chosen {
        let stem = safe_file_stem(&item.file_stem().unwrap_or_default().to_string_lossy());
        let c = match container::open(item) {
            Ok(c) => c,
            Err(e) => {
                movies.push(MovieResult {
                    label: stem.clone(),
                    dir: req.out_dir.join(&stem),
                    rel_dir: stem,
                    outcome: Err(e.to_string()),
                    lingo: Lingo::Off,
                    movie_file: None,
                    controls: None,
                    compat: None,
                });
                continue;
            }
        };
        let found = container::movies(&c);
        let standalone = c.kind == container::ContainerKind::Standalone;
        for (i, e) in found.iter().enumerate() {
            let mut label = if found.len() == 1 {
                stem.clone()
            } else {
                format!("{stem}_{}", i + 1)
            };
            // two movies of the same name in different folders
            let base = label.clone();
            let mut n = 2;
            while !used.insert(label.to_ascii_lowercase()) {
                label = format!("{base}_{n}");
                n += 1;
            }
            let dir = req.out_dir.join(&label);
            let sub = Request {
                input: item,
                out_dir: &dir,
                options: req.options.clone(),
                decompiler: req.decompiler.clone(),
                viewer: false,
                linking: linking.clone(),
            };
            let (outcome, lingo, movie_file, controls, compat) =
                match container::extract(&c.data, e) {
                    Ok(bytes) => {
                        let file_name = if standalone && found.len() == 1 {
                            item.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        } else {
                            format!("{label}.{}", e.kind.extension())
                        };
                        let movie_file = save_movie(&dir, &file_name, &bytes);
                        if let Some(copy) = &movie_file {
                            let rel = if standalone && found.len() == 1 {
                                crate::play::movie_rel(&project.root, item)
                            } else {
                                Some(safe_file_stem(&file_name))
                            };
                            if let Some(rel) = rel {
                                playable.push(crate::play::PlayMovie {
                                    source: item.clone(),
                                    rel,
                                    copy: copy.clone(),
                                    export_dir: dir.clone(),
                                });
                            }
                        }
                        let (outcome, lingo) = export_one(&label, e, &bytes, &dir, &sub);
                        let controls = controls_for(&dir, &lingo, &bytes);
                        let compat = compat_for(&dir, &lingo, &bytes, &outcome);
                        (outcome, lingo, movie_file, controls, compat)
                    }
                    Err(err) => (Err(err.to_string()), Lingo::Off, None, None, None),
                };
            movies.push(MovieResult {
                rel_dir: label.clone(),
                label,
                dir,
                outcome,
                lingo,
                movie_file,
                controls,
                compat,
            });
        }
    }
    if !playable.is_empty() {
        let start = start_movie(&project, &playable);
        crate::play::build(req.out_dir, &project.root, &playable, &start)?;
    }
    let exported: Vec<MovieExport> = movies
        .iter()
        .filter_map(|m| {
            Some(MovieExport {
                label: m.label.clone(),
                dir: m.rel_dir.clone(),
                report: m.outcome.as_ref().ok()?.clone(),
            })
        })
        .collect();
    let viewer = if exported.is_empty() {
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

/// What the user gave: one file, a folder, a disc image (mounted while this
/// value lives) or an archive (expanded into a temporary folder that lives
/// as long as this value).
#[derive(Debug)]
pub enum Source {
    File(PathBuf),
    Folder(PathBuf),
    Disc {
        /// The file the user gave (the `.iso`, `.bin`, `.cue`, `.image`).
        image: PathBuf,
        mounted: crate::disc::Mounted,
        /// The converted image, for formats hdiutil cannot mount directly.
        /// Declared after `mounted`, so it is removed after the detach.
        scratch: Option<Scratch>,
    },
    Archive {
        archive: PathBuf,
        /// What the archive held.
        folder: Scratch,
    },
}

/// Open `path` as the kind of source it is, with unar from its usual places
/// (see [`open_source_with`]).
pub fn open_source(path: &Path) -> Result<Source> {
    open_source_with(path, crate::archive::Unarchiver::locate().as_ref())
}

/// Open `path` as the kind of source it is. A folder (but not an `.app`
/// bundle) is a project; a disc image is mounted read-only; a raw `.bin`,
/// a CUE sheet or a Disk Copy 4.2 image is converted into a temporary image
/// first; an archive is expanded with `unar` (refused with how to get it if
/// `unar` is `None`); a Toast burn project is refused with an explanation;
/// anything else is a single file.
pub fn open_source_with(path: &Path, unar: Option<&Unarchiver>) -> Result<Source> {
    let is_app = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    if path.is_dir() {
        return Ok(if is_app {
            Source::File(path.to_path_buf())
        } else {
            Source::Folder(path.canonicalize()?)
        });
    }
    let disc = |mounted, scratch| -> Result<Source> {
        Ok(Source::Disc {
            image: path.canonicalize()?,
            mounted,
            scratch,
        })
    };
    match crate::disc::detect(path)? {
        DiscKind::Image => disc(crate::disc::mount(path)?, None),
        DiscKind::RawCd => {
            let scratch = Scratch::new("revival-cd")?;
            let iso = scratch.path().join("image.iso");
            legacy::bin_to_iso(path, &iso)?;
            disc(crate::disc::mount(&iso)?, Some(scratch))
        }
        DiscKind::Cue => {
            let track = legacy::cue_data_track(path)?;
            let scratch = Scratch::new("revival-cd")?;
            let iso = scratch.path().join("image.iso");
            legacy::convert_track(&track, &iso)?;
            disc(crate::disc::mount(&iso)?, Some(scratch))
        }
        DiscKind::DiskCopy42 => {
            let scratch = Scratch::new("revival-dc42")?;
            let raw = scratch.path().join("disk.img");
            legacy::dc42_to_raw(path, &raw)?;
            let volume = legacy::mac_volume(&raw);
            if volume == legacy::MacVolume::Mfs {
                return Err(Error::Unsupported(
                    "this Disk Copy image holds a 400K MFS disk (the Macintosh File System of \
                     1984-1986), which current macOS cannot mount. Open it in an emulator such as \
                     Mini vMac instead."
                        .into(),
                ));
            }
            match crate::disc::mount_raw(&raw) {
                Ok(m) => disc(m, Some(scratch)),
                Err(e) if volume == legacy::MacVolume::Hfs => Err(Error::Unsupported(format!(
                    "this Disk Copy image holds an HFS (\"Mac OS Standard\") disk, which macOS \
                     10.15 and later no longer mount ({e}). Open it in an emulator such as \
                     Basilisk II instead."
                ))),
                Err(e) => Err(e),
            }
        }
        DiscKind::Archive(format) => {
            let Some(unar) = unar else {
                return Err(Error::Unsupported(crate::disc::explain(
                    &DiscKind::Archive(format),
                )));
            };
            let folder = Scratch::new("revival-arc")?;
            // unar's failures are about this input, not a decompiler
            unar.extract(path, folder.path()).map_err(|e| match e {
                Error::Tool(m) => {
                    Error::Unsupported(format!("the {format} archive could not be expanded ({m})"))
                }
                other => other,
            })?;
            Ok(Source::Archive {
                archive: path.canonicalize()?,
                folder,
            })
        }
        DiscKind::NotADisc => Ok(Source::File(path.to_path_buf())),
        other => Err(Error::Unsupported(crate::disc::explain(&other))),
    }
}

impl Source {
    /// The temporary folder this source keeps (a converted image, or what
    /// an archive held), removed when the source is dropped.
    pub fn scratch(&self) -> Option<&Path> {
        match self {
            Source::Disc { scratch, .. } => scratch.as_ref().map(Scratch::path),
            Source::Archive { folder, .. } => Some(folder.path()),
            Source::File(_) | Source::Folder(_) => None,
        }
    }

    /// The folder this source is exported from as a project (the folder,
    /// the mounted volume, or what the archive held); `None` for a file or
    /// a disc with no readable volume.
    pub fn project_root(&self) -> Option<&Path> {
        match self {
            Source::File(_) => None,
            Source::Folder(root) => Some(root),
            Source::Disc { mounted, .. } => mounted.best(),
            Source::Archive { folder, .. } => Some(folder.path()),
        }
    }

    /// Export this source into `out_dir`: a file through [`export_input`],
    /// a folder, disc or archive through [`export_project`], named after
    /// the file the user gave.
    pub fn export(
        &self,
        out_dir: &Path,
        options: &Options,
        decompiler: Option<Decompiler>,
        linking: Option<Linking>,
    ) -> Result<Summary> {
        let project = |root: &Path, title: Option<&str>| {
            export_project(&ProjectRequest {
                root,
                title,
                out_dir,
                options: options.clone(),
                decompiler: decompiler.clone(),
                linking: linking.clone(),
            })
        };
        match self {
            Source::File(input) => export_input(&Request {
                input,
                out_dir,
                options: options.clone(),
                decompiler: decompiler.clone(),
                viewer: true,
                linking: linking.clone(),
            }),
            Source::Folder(root) => project(root, None),
            Source::Disc { image, mounted, .. } => {
                let volume = mounted.best().ok_or_else(|| {
                    Error::Unsupported(format!("{}: no readable volume", image.display()))
                })?;
                let name = image
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                project(volume, Some(&name))
            }
            Source::Archive { archive, folder } => {
                let name = archive
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                project(folder.path(), Some(&name))
            }
        }
    }
}

/// The first member names of a movie: enough to tell movies apart.
fn signature(bytes: &[u8]) -> Option<Vec<String>> {
    let movie = crate::riff::Movie::parse(bytes).ok()?;
    let members = crate::cast::members(&movie).ok()?;
    Some(members.iter().take(40).map(|m| m.name.clone()).collect())
}

/// Which movie the work starts with: the one the projector opens first,
/// recognised among the loose movies by its members; otherwise the first.
fn start_movie(project: &crate::project::Project, playable: &[crate::play::PlayMovie]) -> String {
    let first = playable.first().map(|m| m.rel.clone()).unwrap_or_default();
    let Some(projector) = project.best_projector() else {
        return first;
    };
    let opening = container::open(&projector).ok().and_then(|c| {
        let e = container::movies(&c).into_iter().next()?;
        signature(&container::extract(&c.data, &e).ok()?)
    });
    let Some(opening) = opening else { return first };
    playable
        .iter()
        .find(|m| {
            std::fs::read(&m.copy)
                .ok()
                .and_then(|b| signature(&b))
                .as_ref()
                == Some(&opening)
        })
        .map_or(first, |m| m.rel.clone())
}

/// The controls of a movie whose Lingo was restored into `<dir>/lingo/`,
/// written to `<dir>/controls.json`. Cast library and member names come from
/// the movie when it can be read (keys built into names need them).
fn controls_for(dir: &Path, lingo: &Lingo, bytes: &[u8]) -> Option<crate::controls::Controls> {
    if !matches!(lingo, Lingo::Restored(_)) {
        return None;
    }
    let scripts = crate::controls::read_scripts(&dir.join("lingo"));
    let mut names = Vec::new();
    if let Ok(movie) = crate::riff::Movie::parse(bytes) {
        names.extend(crate::cast::library_names(&movie).unwrap_or_default());
        if let Ok(members) = crate::cast::members(&movie) {
            names.extend(
                members
                    .into_iter()
                    .map(|m| m.name)
                    .filter(|n| !n.is_empty()),
            );
        }
    }
    let controls = crate::controls::analyse(&scripts, &names);
    let _ = std::fs::write(dir.join("controls.json"), controls.to_json());
    Some(controls)
}

/// The compatibility report of a movie, written to `<dir>/compat.json`:
/// asset Xtras of its members, scripting Xtras in its restored Lingo (if
/// any) and linked files that were not found.
fn compat_for(
    dir: &Path,
    lingo: &Lingo,
    bytes: &[u8],
    outcome: &std::result::Result<Report, String>,
) -> Option<crate::compat::Report> {
    let mut assets = Vec::new();
    if let Ok(movie) = crate::riff::Movie::parse(bytes)
        && let Ok(members) = crate::cast::members(&movie)
    {
        // only Xtra members carry an Xtra name (QuickTime arrives as OLE);
        // a member whose header cannot be parsed has no data to read
        for m in members.iter().filter(|m| {
            matches!(
                m.kind,
                crate::cast::MemberKind::Xtra | crate::cast::MemberKind::Ole
            )
        }) {
            if let Some(name) = crate::compat::xtra_name(m.specific) {
                assets.push(name);
            }
        }
    }
    let scripts = if matches!(lingo, Lingo::Restored(_)) {
        crate::controls::read_scripts(&dir.join("lingo"))
    } else {
        Vec::new()
    };
    let missing = outcome.as_ref().map_or(0, |r| {
        r.rows
            .iter()
            .filter(|row| {
                row.note.starts_with("linked file not found")
                    || row.note.contains("matches") && row.note.starts_with("linked file")
            })
            .count()
    });
    let report = crate::compat::assess(&assets, &scripts, missing);
    let _ = std::fs::write(dir.join("compat.json"), report.to_json());
    Some(report)
}
