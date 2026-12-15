//! Director Revival desktop app: choose or drop a Director file, export it
//! with the shared pipeline into `~/Documents/Director Revival/<name>/`, then
//! open the viewer or show the folder.
//!
//! The page has no file-system access: files are chosen, exported and
//! opened by the commands below, and the open/reveal commands accept only
//! paths inside an export this run of the app created.
//!
//! "Play" opens a player window running dirplayer-rs (GPL-3.0, bundled as
//! `ui/vendor/dirplayer-polyfill.js`). It reads the movie through the
//! `revival://` scheme, which serves only regular files inside this run's
//! exports ([`places::resolve_served`]); the player window has no IPC
//! capability.

pub mod library;
pub mod places;
pub mod playerlog;
pub mod preview;
pub mod site;
pub mod zoom;

use library::{Entry, Library, StoredMovie};
use revival_core::decompiler::Decompiler;
use revival_core::export::Options;
use revival_core::pipeline::{self, Lingo};
use revival_core::text;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

/// Export folders created by this run; the only places the page may open.
#[derive(Default)]
struct Exports(Mutex<Vec<PathBuf>>);

/// Canonical paths of the movies this run issued play URLs for; the only
/// files `revival://` serves.
#[derive(Default)]
struct Playable(Mutex<Vec<PathBuf>>);

/// Commands are for the main window only. The player window runs third-party
/// code (dirplayer) and the movie's own Lingo, so it must not reach them even
/// though Tauri injects the IPC bridge into every window of the app.
fn require_main(window: &tauri::Window) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("this command is only available in the main window".into())
    }
}

#[derive(Serialize)]
pub struct MovieView {
    pub label: String,
    pub exported: usize,
    pub unsupported: usize,
    pub skipped: usize,
    pub failed: usize,
    pub lingo: String,
    pub error: Option<String>,
    /// `revival://localhost/<export>/<movie path>`, if the movie can be played.
    pub play_url: Option<String>,
    /// One-line summary of the mouse and keyboard controls, when known.
    pub controls: Option<String>,
    /// The controls in plain sentences (from `controls.json`).
    pub controls_lines: Vec<String>,
    /// The compatibility summary and items (from `compat.json`).
    pub compat_summary: Option<String>,
    pub compat_items: Vec<CompatView>,
}

/// One compatibility item, for the page.
#[derive(Serialize, Default)]
pub struct CompatView {
    pub name: String,
    pub status: String,
    pub uses: u64,
    pub note: String,
}

/// Read one of our JSON reports from an export folder: at most 1 MiB, never
/// through a symlink; anything odd gives nothing.
fn read_report(dir: &std::path::Path, name: &str) -> Option<serde_json::Value> {
    let path = dir.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
}

/// The controls lines and compatibility report of a movie's export folder.
fn movie_reports(dir: &std::path::Path) -> (Vec<String>, Option<String>, Vec<CompatView>) {
    let clip = |s: &str| text::for_terminal(s, 300);
    let lines = read_report(dir, "controls.json")
        .and_then(|v| v.get("lines").and_then(|l| l.as_array()).cloned())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(clip))
                .take(40)
                .collect()
        })
        .unwrap_or_default();
    let compat = read_report(dir, "compat.json");
    let summary = compat
        .as_ref()
        .and_then(|v| v.get("summary").and_then(|s| s.as_str()).map(clip));
    let items = compat
        .as_ref()
        .and_then(|v| v.get("items").and_then(|i| i.as_array()).cloned())
        .map(|a| {
            a.iter()
                .take(40)
                .map(|i| CompatView {
                    name: clip(i.get("name").and_then(|x| x.as_str()).unwrap_or("")),
                    status: clip(i.get("status").and_then(|x| x.as_str()).unwrap_or("")),
                    uses: i.get("uses").and_then(|x| x.as_u64()).unwrap_or(0),
                    note: clip(i.get("note").and_then(|x| x.as_str()).unwrap_or("")),
                })
                .collect()
        })
        .unwrap_or_default();
    (lines, summary, items)
}

#[derive(Serialize)]
pub struct ExportView {
    /// Library id of this export.
    pub id: String,
    pub title: String,
    pub source: String,
    /// The original file is no longer where it was added from.
    pub source_missing: bool,
    /// The file was already in the library; nothing was exported again.
    pub reused: bool,
    pub out_dir: String,
    pub viewer: Option<String>,
    pub movies: Vec<MovieView>,
    pub incomplete: usize,
    pub lingo_available: bool,
    /// Made while a tool was missing; exporting again repairs it.
    pub outdated: bool,
    /// `<export>/site/` has been written.
    pub site: bool,
    /// `revival://` URL of the start movie of the playable layout
    /// (`play/`), when the export has one: the whole work in one player.
    pub play_url: Option<String>,
}

#[derive(Serialize)]
pub struct LibraryView {
    pub entries: Vec<ExportView>,
    /// Why the saved library could not be read, if it could not.
    pub note: Option<String>,
}

/// The saved library and why loading it failed, if it did.
struct LibraryState {
    lib: Mutex<Library>,
    note: Mutex<Option<String>>,
}

/// `~/Documents/Director Revival`: every export lives here.
fn export_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .document_dir()
        .map_err(|e| e.to_string())?
        .join("Director Revival"))
}

fn library_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("library.json"))
}

fn save_library(app: &tauri::AppHandle, lib: &Library) -> Result<(), String> {
    lib.save(&library_file(app)?)
        .map_err(|e| format!("could not save the library: {e}"))
}

#[tauri::command]
async fn choose_file(window: tauri::Window, app: tauri::AppHandle) -> Option<String> {
    require_main(&window).ok()?;
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose a Director projector, movie or cast")
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
async fn choose_folder(window: tauri::Window, app: tauri::AppHandle) -> Option<String> {
    require_main(&window).ok()?;
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose a folder or mounted disc with a Director work")
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
async fn export_file(
    window: tauri::Window,
    app: tauri::AppHandle,
    path: String,
    encoding: Option<String>,
) -> Result<ExportView, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || run_export(&app, &path, encoding.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

/// The encoding label the page sent: `None` for automatic.
fn encoding_label(encoding: Option<&str>) -> Result<Option<String>, String> {
    match encoding.filter(|e| !e.is_empty() && *e != "auto") {
        Some(label) => {
            text::encoding_for_label(label).ok_or_else(|| format!("unknown encoding: {label}"))?;
            Ok(Some(label.to_owned()))
        }
        None => Ok(None),
    }
}

/// Export `input` into `out_dir` and describe the result as a library entry.
fn export_entry(
    source: &pipeline::Source,
    input: &std::path::Path,
    out_dir: &std::path::Path,
    final_dir: &std::path::Path,
    encoding: Option<&str>,
    fingerprint: String,
    content: Option<String>,
) -> Result<Entry, String> {
    let decompiler = Decompiler::locate();
    let lingo_available = decompiler.is_some();
    let options = Options {
        encoding: encoding.and_then(text::encoding_for_label),
        ..Options::default()
    };
    let linking = Some(pipeline::Linking {
        root: None,
        video: revival_core::video::VideoConverter::locate(),
    });
    let summary = source
        .export(out_dir, &options, decompiler, linking)
        .map_err(|e| text::for_terminal(&e.to_string(), 2000))?;
    let incomplete = summary.failed();
    let movies = summary
        .movies
        .iter()
        .map(|m| {
            let (exported, unsupported, skipped, failed) =
                m.outcome.as_ref().map_or((0, 0, 0, 0), |r| {
                    (r.exported, r.unsupported, r.skipped, r.failed)
                });
            StoredMovie {
                label: m.label.clone(),
                rel_dir: m.rel_dir.clone(),
                exported,
                unsupported,
                skipped,
                failed,
                lingo: match &m.lingo {
                    Lingo::Off => "off".into(),
                    Lingo::Restored(n) => format!("{n}"),
                    Lingo::Failed(e) => format!("failed: {}", text::for_terminal(e, 600)),
                },
                error: m.outcome.as_ref().err().map(|e| text::for_terminal(e, 600)),
                controls: m.controls.as_ref().map(|c| c.summary()),
            }
        })
        .collect();
    Ok(Entry {
        id: fingerprint[..16].to_owned(),
        fingerprint,
        encoding: encoding.map(str::to_owned),
        source: input.to_path_buf(),
        title: summary.title.clone(),
        out_dir: final_dir.to_path_buf(),
        added: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        incomplete,
        lingo_available,
        viewer: summary.viewer.is_ok(),
        movies,
        content,
    })
}

/// Index of `out_dir` in this run's exports, adding it if needed.
fn register_export(app: &tauri::AppHandle, out_dir: &std::path::Path) -> Option<usize> {
    let exports = app.state::<Exports>();
    let mut list = exports.0.lock().ok()?;
    if let Some(i) = list.iter().position(|p| p == out_dir) {
        return Some(i);
    }
    list.push(out_dir.to_path_buf());
    Some(list.len() - 1)
}

/// What the page shows for a library entry. Registers its folder as one the
/// page may open and its movies (found on disk) as playable.
fn view_of(app: &tauri::AppHandle, e: &Entry, reused: bool) -> ExportView {
    let index = register_export(app, &e.out_dir);
    let root = e
        .out_dir
        .canonicalize()
        .unwrap_or_else(|_| e.out_dir.clone());
    let files = e.movie_files();
    let movies = e
        .movies
        .iter()
        .map(|m| {
            let rel = if m.rel_dir.is_empty()
                || !m.rel_dir.chars().all(|c| c != '/' && c != '\\')
                || m.rel_dir == ".."
            {
                e.out_dir.clone()
            } else {
                e.out_dir.join(&m.rel_dir)
            };
            let reports = movie_reports(&rel);
            MovieView {
                label: m.label.clone(),
                exported: m.exported,
                unsupported: m.unsupported,
                skipped: m.skipped,
                failed: m.failed,
                lingo: m.lingo.clone(),
                error: m.error.clone(),
                controls: m.controls.clone(),
                controls_lines: reports.0,
                compat_summary: reports.1,
                compat_items: reports.2,
                play_url: index.and_then(|i| {
                    let (_, real) = files.iter().find(|(label, _)| *label == m.label)?;
                    let rel = real.strip_prefix(&root).ok()?;
                    if let Ok(mut list) = app.state::<Playable>().0.lock()
                        && !list.contains(real)
                    {
                        list.push(real.clone());
                    }
                    Some(format!("{PLAY_ORIGIN}{i}/{}", places::encode_path(rel)))
                }),
            }
        })
        .collect();
    // a project's playable layout: serve exactly what its links.json lists
    let play_url = index.and_then(|i| {
        let play = e.out_dir.join("play");
        let allow = places::play_allowlist(&play).ok()?;
        let start = std::fs::read(play.join("links.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v.get("start").and_then(|s| s.as_str()).map(str::to_owned))?;
        let start_file = play.join(&start).canonicalize().ok()?;
        if !allow.contains(&start_file) {
            return None;
        }
        if let Ok(mut list) = app.state::<Playable>().0.lock() {
            for f in allow {
                if !list.contains(&f) {
                    list.push(f);
                }
            }
        }
        let rel = start_file.strip_prefix(&root).ok()?;
        Some(format!("{PLAY_ORIGIN}{i}/{}", places::encode_path(rel)))
    });
    let viewer = e.out_dir.join("index.html");
    ExportView {
        id: e.id.clone(),
        title: e.title.clone(),
        source: e.source.to_string_lossy().into_owned(),
        source_missing: !e.source_exists(),
        reused,
        out_dir: e.out_dir.to_string_lossy().into_owned(),
        viewer: (e.viewer && viewer.is_file()).then(|| viewer.to_string_lossy().into_owned()),
        movies,
        incomplete: e.incomplete,
        lingo_available: e.lingo_available,
        outdated: e.made_without_tools(),
        site: e.out_dir.join("site").join("index.html").is_file(),
        play_url,
    }
}

/// Open what the user gave (file, folder, disc image or archive) and
/// fingerprint it for the library: a file by its bytes and the linked files
/// found next to it, a folder by the content of the Director files it would
/// export and their linked files, a disc image or archive by its bytes.
fn open_and_fingerprint(
    input: &std::path::Path,
    encoding: Option<&str>,
) -> Result<(pipeline::Source, String), String> {
    let source =
        pipeline::open_source(input).map_err(|e| text::for_terminal(&e.to_string(), 2000))?;
    let fp = match &source {
        pipeline::Source::File(p) => {
            let data = revival_core::container::open(p)
                .map_err(|e| text::for_terminal(&e.to_string(), 2000))?
                .data;
            let links = pipeline::linked_files(p, &pipeline::Linking::default());
            library::fingerprint_with_links(&data, encoding, &links)
        }
        pipeline::Source::Folder(root) => library::fingerprint_folder(root, encoding)?,
        pipeline::Source::Disc { image, .. } | pipeline::Source::Archive { archive: image, .. } => {
            library::fingerprint_file(image, encoding).map_err(|e| e.to_string())?
        }
    };
    Ok((source, fp))
}

fn run_export(
    app: &tauri::AppHandle,
    path: &str,
    encoding: Option<&str>,
) -> Result<ExportView, String> {
    let input = PathBuf::from(path);
    let encoding = encoding_label(encoding)?;
    let state = app.state::<LibraryState>();
    let root = export_root(app)?;
    // an export of this app given back: open the entry it belongs to
    let owner = state
        .lib
        .lock()
        .ok()
        .and_then(|lib| lib.owner_of(&input).filter(|e| e.out_dir.is_dir()).cloned());
    if let Some(entry) = owner {
        return Ok(view_of(app, &entry, true));
    }
    if let (Ok(inside), Ok(exports)) = (input.canonicalize(), root.canonicalize())
        && inside.starts_with(&exports)
    {
        return Err(
            "this is in Director Revival's own export folder; add the original work instead".into(),
        );
    }
    let (source, fp) = open_and_fingerprint(&input, encoding.as_deref())?;
    let content = library::content_key(&source, encoding.as_deref()).ok();
    // the same input, or the same movies in another wrapper (the projector
    // alone, a folder, disc or archive holding it), with the same encoding:
    // show the export it already has
    let known = state.lib.lock().ok().and_then(|lib| {
        lib.find(&fp)
            .or_else(|| content.as_deref().and_then(|k| lib.find_content(k)))
            .filter(|e| e.out_dir.is_dir())
            .cloned()
    });
    if let Some(entry) = known {
        // an export made before the tools were bundled lacks video or Lingo:
        // repair it now, keeping the old one if that fails
        if entry.made_without_tools() && entry.source_exists() {
            drop(source);
            if let Ok(view) = run_reexport(app, &entry.id) {
                return Ok(view);
            }
        }
        return Ok(view_of(app, &entry, true));
    }
    // a folder keeps its whole name (no extension to drop)
    let title = if matches!(source, pipeline::Source::Folder(_)) {
        input.file_name()
    } else {
        input.file_stem()
    }
    .unwrap_or_default()
    .to_string_lossy()
    .into_owned();
    let out_dir = places::allocate_output(&root, &title).map_err(|e| e.to_string())?;
    let entry = export_entry(
        &source,
        &input,
        &out_dir,
        &out_dir,
        encoding.as_deref(),
        fp,
        content,
    )?;
    // a disc image is detached now
    drop(source);
    let view = view_of(app, &entry, false);
    let mut lib = state.lib.lock().map_err(|e| e.to_string())?;
    lib.upsert(entry);
    save_library(app, &lib)?;
    Ok(view)
}

#[tauri::command]
fn library_list(window: tauri::Window, app: tauri::AppHandle) -> Result<LibraryView, String> {
    require_main(&window)?;
    let state = app.state::<LibraryState>();
    let entries: Vec<Entry> = state.lib.lock().map_err(|e| e.to_string())?.entries.clone();
    let note = state.note.lock().ok().and_then(|mut n| n.take());
    Ok(LibraryView {
        entries: entries.iter().map(|e| view_of(&app, e, false)).collect(),
        note,
    })
}

/// Write `<export>/site/`, a static website that plays the entry's movies,
/// and return its folder.
#[tauri::command]
async fn export_site(
    window: tauri::Window,
    app: tauri::AppHandle,
    id: String,
) -> Result<String, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || run_export_site(&app, &id))
        .await
        .map_err(|e| e.to_string())?
}

fn run_export_site(app: &tauri::AppHandle, id: &str) -> Result<String, String> {
    let entry = app
        .state::<LibraryState>()
        .lib
        .lock()
        .map_err(|e| e.to_string())?
        .by_id(id)
        .cloned()
        .ok_or("not in the library")?;
    let movies: Vec<site::SiteMovie> = entry
        .movie_files()
        .into_iter()
        .map(|(label, file)| {
            let stage = std::fs::read(&file).ok().and_then(|b| {
                revival_core::riff::Movie::parse(&b)
                    .ok()
                    .and_then(|m| m.stage_size())
            });
            site::SiteMovie { label, file, stage }
        })
        .collect();
    if movies.is_empty() {
        return Err("this export has no playable movie".into());
    }
    let resolver = app.asset_resolver();
    let polyfill = resolver
        .get("vendor/dirplayer-polyfill.js".into())
        .ok_or("the player is missing from this build")?;
    let license = resolver
        .get("vendor/LICENSE-dirplayer".into())
        .ok_or("the player licence is missing from this build")?;
    let assets = site::Assets {
        polyfill: &polyfill.bytes,
        license: &license.bytes,
    };
    let play = entry.out_dir.join("play");
    let play = play.join("links.json").is_file().then_some(play.as_path());
    let dir = site::build_with_play(&entry.out_dir, &entry.title, &movies, play, &assets)
        .map_err(|e| format!("could not write the site: {e}"))?;
    register_export(app, &entry.out_dir);
    Ok(dir.to_string_lossy().into_owned())
}

/// Serve the entry's static site on 127.0.0.1 and open it in the default
/// browser (browsers will not play it from `file://`).
#[tauri::command]
fn preview_site(window: tauri::Window, app: tauri::AppHandle, id: String) -> Result<(), String> {
    require_main(&window)?;
    let entry = app
        .state::<LibraryState>()
        .lib
        .lock()
        .map_err(|e| e.to_string())?
        .by_id(&id)
        .cloned()
        .ok_or("not in the library")?;
    let site = entry.out_dir.join("site");
    if !site.join("index.html").is_file() {
        return Err("export the static site first".into());
    }
    let port = preview::start(&site).map_err(|e| format!("could not start the preview: {e}"))?;
    std::process::Command::new("/usr/bin/open")
        .arg(format!("http://127.0.0.1:{port}/"))
        .status()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Remove an entry and move its export folder to the Trash. The original
/// work is never touched. If the folder cannot be moved, the entry stays.
#[tauri::command]
fn remove_from_library(
    window: tauri::Window,
    app: tauri::AppHandle,
    id: String,
) -> Result<(), String> {
    require_main(&window)?;
    let state = app.state::<LibraryState>();
    let mut lib = state.lib.lock().map_err(|e| e.to_string())?;
    let entry = lib.by_id(&id).cloned().ok_or("not in the library")?;
    let others: Vec<PathBuf> = lib
        .entries
        .iter()
        .filter(|e| e.id != id)
        .map(|e| e.out_dir.clone())
        .collect();
    let folder =
        places::deletable_export(&export_root(&app)?, &entry.out_dir, &entry.source, &others)
            .map_err(|e| e.to_string())?;
    if let Some(folder) = folder {
        places::move_to_trash(&folder)
            .map_err(|e| format!("could not move the export to the Trash: {e}"))?;
    }
    lib.remove(&id);
    save_library(&app, &lib)
}

/// Export an entry's source again, into a scratch folder that then replaces
/// the old export (same folder name, so no duplicates).
#[tauri::command]
async fn reexport(
    window: tauri::Window,
    app: tauri::AppHandle,
    id: String,
) -> Result<ExportView, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || run_reexport(&app, &id))
        .await
        .map_err(|e| e.to_string())?
}

fn run_reexport(app: &tauri::AppHandle, id: &str) -> Result<ExportView, String> {
    let state = app.state::<LibraryState>();
    let old = state
        .lib
        .lock()
        .map_err(|e| e.to_string())?
        .by_id(id)
        .cloned()
        .ok_or("not in the library")?;
    if !old.source_exists() {
        return Err(format!(
            "the original file is no longer at {}",
            text::for_terminal(&old.source.to_string_lossy(), 600)
        ));
    }
    let (source, fp) = open_and_fingerprint(&old.source, old.encoding.as_deref())?;
    let content = library::content_key(&source, old.encoding.as_deref()).ok();
    let root = export_root(app)?;
    let scratch = places::allocate_scratch(&root, &old.title).map_err(|e| e.to_string())?;
    let entry = match export_entry(
        &source,
        &old.source,
        &scratch,
        &old.out_dir,
        old.encoding.as_deref(),
        fp,
        content,
    ) {
        Ok(e) => e,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&scratch);
            return Err(e);
        }
    };
    // a disc image is detached now
    drop(source);
    if let Err(e) = places::swap_in(&root, &old.out_dir, &scratch) {
        let _ = std::fs::remove_dir_all(&scratch);
        return Err(format!("could not replace the old export: {e}"));
    }
    let view = view_of(app, &entry, false);
    let mut lib = state.lib.lock().map_err(|e| e.to_string())?;
    lib.remove(&old.id);
    lib.upsert(entry);
    save_library(app, &lib)?;
    Ok(view)
}

/// Resolve `path` only if it lies inside an export created by this run.
fn allowed(app: &tauri::AppHandle, path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    let ok = app
        .state::<Exports>()
        .0
        .lock()
        .map(|list| list.iter().any(|root| places::is_inside(root, &p)))
        .unwrap_or(false);
    if ok {
        Ok(p)
    } else {
        Err("not an export of this session".into())
    }
}

#[tauri::command]
fn open_in_browser(
    window: tauri::Window,
    app: tauri::AppHandle,
    path: String,
) -> Result<(), String> {
    require_main(&window)?;
    let p = allowed(&app, &path)?;
    std::process::Command::new("/usr/bin/open")
        .arg(&p)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn reveal_in_finder(
    window: tauri::Window,
    app: tauri::AppHandle,
    path: String,
) -> Result<(), String> {
    require_main(&window)?;
    let p = allowed(&app, &path)?;
    std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&p)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(())
}

const PLAY_ORIGIN: &str = "revival://localhost/";
/// Origin of the app's own pages (macOS custom protocol).
const APP_ORIGIN: &str = "tauri://localhost";

/// Serve `revival://localhost/<export>/<path>`: GET only, and only the movies
/// this run issued play URLs for.
fn serve_revival(
    app: &tauri::AppHandle,
    request: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    // CORS only for the app's own pages (the player is served from tauri://localhost)
    let origin = request
        .headers()
        .get("Origin")
        .and_then(|v| v.to_str().ok())
        .filter(|o| *o == APP_ORIGIN)
        .map(str::to_owned);
    let respond = |status: u16, body: Vec<u8>, kind: &str| {
        let mut r = tauri::http::Response::builder()
            .status(status)
            .header("Content-Type", kind)
            .header("X-Content-Type-Options", "nosniff")
            .header("Cache-Control", "no-store");
        if let Some(o) = &origin {
            r = r.header("Access-Control-Allow-Origin", o.as_str());
        }
        r.body(body).unwrap_or_default()
    };
    if request.method() != tauri::http::Method::GET {
        return respond(405, Vec::new(), "text/plain");
    }
    let exports = app
        .state::<Exports>()
        .0
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default();
    let playable = app
        .state::<Playable>()
        .0
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default();
    match places::serve_allowed(&exports, &playable, request.uri().path()).and_then(|p| {
        std::fs::read(&p)
            .ok()
            .map(|b| (places::content_type(&p), b))
    }) {
        Some((kind, bytes)) => respond(200, bytes, kind),
        None => respond(404, Vec::new(), "text/plain"),
    }
}

#[tauri::command]
async fn open_player(
    window: tauri::Window,
    app: tauri::AppHandle,
    url: String,
    title: String,
) -> Result<(), String> {
    require_main(&window)?;
    let exports = app
        .state::<Exports>()
        .0
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default();
    let playable = app
        .state::<Playable>()
        .0
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default();
    let movie_file = url
        .strip_prefix(PLAY_ORIGIN)
        .and_then(|rest| places::serve_allowed(&exports, &playable, &format!("/{rest}")))
        .ok_or("not a movie of this session")?;
    // the stage size from the movie itself, so the player can fit it before
    // the canvas has a size (compressed movies: unknown, the player keeps 1:1)
    let stage = std::fs::read(&movie_file).ok().and_then(|bytes| {
        revival_core::riff::Movie::parse(&bytes)
            .ok()
            .and_then(|m| m.stage_size())
    });
    let stage_param = stage.map_or(String::new(), |(w, h)| format!("&stage={w}x{h}"));
    if let Ok(mut settings) = app.state::<PlayerState>().0.lock() {
        settings.stage = stage;
    }
    let encoded: String = url
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let window_title = format!(
        "{} \u{2014} Director Revival",
        text::for_terminal(&title, 200)
    );
    // One player window at a time. Playing again reuses it: the page is
    // reloaded with a fresh query, so the old runtime (wasm VM, audio,
    // timers) is torn down and a new one starts. Closing the window frees it.
    static GENERATION: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    app.state::<playerlog::Budget>().reset();
    let fragment = format!("movie={encoded}{stage_param}");
    let page = format!("player.html?run={n}#{fragment}");
    if let Some(player) = app.get_webview_window(PLAYER_LABEL) {
        let mut url = player.url().map_err(|e| e.to_string())?;
        url.set_path("/player.html");
        url.set_query(Some(&format!("run={n}")));
        url.set_fragment(Some(&fragment));
        player.navigate(url).map_err(|e| e.to_string())?;
        player.set_title(&window_title).map_err(|e| e.to_string())?;
        let _ = player.unminimize();
        player.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(&app, PLAYER_LABEL, tauri::WebviewUrl::App(page.into()))
        .title(window_title)
        .inner_size(820.0, 640.0)
        .min_inner_size(320.0, 240.0)
        .resizable(true)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The single player window.
const PLAYER_LABEL: &str = "player";

/// Scale mode and the current movie's stage size, for the player window.
struct PlayerSettings {
    mode: zoom::Mode,
    stage: Option<(u32, u32)>,
}

struct PlayerState(Mutex<PlayerSettings>);

/// For the one command the player window may call: it can change only its
/// own page zoom.
fn require_player(window: &tauri::Window) -> Result<(), String> {
    if window.label() == PLAYER_LABEL {
        Ok(())
    } else {
        Err("this command is only available in the player window".into())
    }
}

/// Set the player window's page zoom from the scale mode, the window size and
/// the movie's stage size. Page zoom (not a CSS transform) keeps dirplayer's
/// pointer coordinates consistent.
fn apply_zoom(app: &tauri::AppHandle) {
    let Some(player) = app.get_webview_window(PLAYER_LABEL) else {
        return;
    };
    let (mode, stage) = match app.state::<PlayerState>().0.lock() {
        Ok(s) => (s.mode, s.stage),
        Err(_) => return,
    };
    let (Ok(size), Ok(factor)) = (player.inner_size(), player.scale_factor()) else {
        return;
    };
    let logical = size.to_logical::<f64>(factor);
    let z = stage.map_or(1.0, |st| {
        zoom::zoom_for(mode, (logical.width, logical.height), st)
    });
    let _ = player.set_zoom(z);
}

/// Errors from the player page (Lingo script errors, page errors), appended
/// to `player.log` in the app's log folder. Player window only; the text is
/// untrusted and [`playerlog::append`] bounds and sanitizes it.
#[tauri::command]
fn player_log(
    window: tauri::Window,
    app: tauri::AppHandle,
    lines: Vec<String>,
) -> Result<(), String> {
    require_player(&window)?;
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let budget = app.state::<playerlog::Budget>();
    playerlog::append_budgeted(&budget, &dir.join("player.log"), &lines, 1 << 20)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_scale_mode(
    window: tauri::Window,
    app: tauri::AppHandle,
    mode: String,
) -> Result<(), String> {
    require_player(&window)?;
    let mode = zoom::Mode::parse(&mode).ok_or("unknown scale mode")?;
    if let Ok(mut s) = app.state::<PlayerState>().0.lock() {
        s.mode = mode;
    }
    apply_zoom(&app);
    Ok(())
}

pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Exports::default())
        .manage(Playable::default())
        .setup(|app| {
            let handle = app.handle();
            let (lib, note) = match (library_file(handle), export_root(handle)) {
                (Ok(file), Ok(root)) => Library::load(&file, &root),
                (Err(e), _) | (_, Err(e)) => (Library::default(), Some(e)),
            };
            app.manage(LibraryState {
                lib: Mutex::new(lib),
                note: Mutex::new(note),
            });
            Ok(())
        })
        // 256 KiB of player log per playback (reset by open_player)
        .manage(playerlog::Budget::new(256 * 1024))
        .manage(PlayerState(Mutex::new(PlayerSettings {
            mode: zoom::Mode::Fit,
            stage: None,
        })))
        .on_window_event(|window, event| {
            if window.label() == PLAYER_LABEL
                && matches!(
                    event,
                    tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
                )
            {
                apply_zoom(window.app_handle());
            }
        })
        .on_page_load(|webview, payload| {
            if webview.label() == PLAYER_LABEL
                && payload.event() == tauri::webview::PageLoadEvent::Finished
            {
                apply_zoom(webview.app_handle());
            }
        })
        .register_uri_scheme_protocol("revival", |ctx, request| {
            serve_revival(ctx.app_handle(), &request)
        })
        .invoke_handler(tauri::generate_handler![
            choose_file,
            choose_folder,
            export_file,
            open_in_browser,
            reveal_in_finder,
            open_player,
            library_list,
            remove_from_library,
            reexport,
            export_site,
            preview_site,
            set_scale_mode,
            player_log
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("Director Revival failed to start: {e}");
        std::process::exit(1);
    }
}
