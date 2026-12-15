//! The saved library: inputs added in earlier runs and where their exports
//! are, so they need not be added again. Stored as JSON in the app's data
//! folder. The file is read back from disk, so it is not trusted: on load an
//! entry survives only if its export folder lies inside the export root, and
//! playable movies are found by looking in that folder, never taken from the
//! file.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// One movie of an export, as reported when it was exported.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredMovie {
    pub label: String,
    /// Sub-folder of the export holding this movie ("" for a single movie).
    pub rel_dir: String,
    pub exported: usize,
    pub unsupported: usize,
    pub skipped: usize,
    pub failed: usize,
    pub lingo: String,
    pub error: Option<String>,
    /// One-line summary of the mouse and keyboard controls, when known.
    #[serde(default)]
    pub controls: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    /// Short id for the page (the start of the fingerprint).
    pub id: String,
    /// [`fingerprint`] of the input: the same file with the same encoding
    /// is the same entry.
    pub fingerprint: String,
    pub encoding: Option<String>,
    /// Where the input was when it was added (it may have moved since).
    pub source: PathBuf,
    pub title: String,
    pub out_dir: PathBuf,
    /// Unix seconds of the last export.
    pub added: u64,
    pub incomplete: usize,
    pub lingo_available: bool,
    /// The export has a viewer page (`index.html`).
    pub viewer: bool,
    pub movies: Vec<StoredMovie>,
    /// [`content_key`] of the input: the same movies in another wrapper (the
    /// projector alone, a folder or disc holding it, an archive of it) are
    /// the same work. Absent in entries saved before it existed.
    #[serde(default)]
    pub content: Option<String>,
}

/// SHA-256 of the input's bytes and the text encoding ("auto" and none are
/// the same), as hex.
pub fn fingerprint(data: &[u8], encoding: Option<&str>) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.update([0u8]);
    h.update(
        encoding
            .filter(|e| !e.is_empty() && *e != "auto")
            .unwrap_or("")
            .as_bytes(),
    );
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// [`fingerprint`] of a file's bytes, read in chunks (disc images can be
/// hundreds of megabytes).
pub fn fingerprint_file(path: &Path, encoding: Option<&str>) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    h.update([0u8]);
    h.update(
        encoding
            .filter(|e| !e.is_empty() && *e != "auto")
            .unwrap_or("")
            .as_bytes(),
    );
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// [`fingerprint`] that also covers the linked files found with the input
/// (relative path, size): the same projector next to a different `DATA`
/// folder is a different entry. With no linked files it equals
/// [`fingerprint`], so earlier library entries keep matching.
pub fn fingerprint_with_links(
    data: &[u8],
    encoding: Option<&str>,
    links: &[(String, u64)],
) -> String {
    if links.is_empty() {
        return fingerprint(data, encoding);
    }
    let mut h = Sha256::new();
    h.update(fingerprint(data, encoding).as_bytes());
    for (rel, size) in links {
        // length-prefixed, so a name cannot run into the size
        h.update((rel.len() as u64).to_be_bytes());
        h.update(rel.as_bytes());
        h.update(size.to_be_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Fingerprint of a folder (or mounted disc) exported as a project: the
/// content digest of each movie or projector it would export, plus the
/// linked files found for them (relative path and size: those can be
/// hundreds of megabytes of video).
pub fn fingerprint_folder(root: &Path, encoding: Option<&str>) -> Result<String, String> {
    let project = revival_core::project::scan(root).map_err(|e| e.to_string())?;
    let linking = revival_core::pipeline::Linking {
        root: Some(project.root.clone()),
        video: None,
    };
    let mut list = Vec::new();
    for item in project.chosen() {
        let rel = item
            .strip_prefix(&project.root)
            .map_or_else(|_| item.display().to_string(), |r| r.display().to_string());
        let (digest, size) = if item.is_dir() {
            // an .app bundle: its projector executable is what counts
            let data = revival_core::container::open(&item)
                .map_err(|e| e.to_string())?
                .data;
            (fingerprint(&data, None), data.len() as u64)
        } else {
            (
                fingerprint_file(&item, None).map_err(|e| e.to_string())?,
                std::fs::metadata(&item).map_or(0, |m| m.len()),
            )
        };
        list.push((format!("movie:{rel}:{digest}"), size));
        list.extend(revival_core::pipeline::linked_files(&item, &linking));
    }
    list.sort();
    list.dedup();
    Ok(fingerprint_with_links(b"revival-folder", encoding, &list))
}

/// Key of what a source would export, whatever wraps it: the content
/// digest of each movie or projector it exports (an `.app` bundle by its
/// projector), sorted, with the encoding. Names and folders do not count,
/// so a movie given alone and a folder, disc or archive holding only that
/// movie have the same key.
pub fn content_key(
    source: &revival_core::pipeline::Source,
    encoding: Option<&str>,
) -> Result<String, String> {
    let items = match source.project_root() {
        Some(root) => revival_core::project::scan(root)
            .map_err(|e| e.to_string())?
            .chosen(),
        None => match source {
            revival_core::pipeline::Source::File(p) => vec![p.clone()],
            _ => return Err("this source has no readable volume".into()),
        },
    };
    let mut digests = Vec::new();
    for item in &items {
        digests.push(if item.is_dir() {
            let data = revival_core::container::open(item)
                .map_err(|e| e.to_string())?
                .data;
            fingerprint(&data, None)
        } else {
            fingerprint_file(item, None).map_err(|e| e.to_string())?
        });
    }
    digests.sort();
    digests.dedup();
    let list: Vec<(String, u64)> = digests.into_iter().map(|d| (d, 0)).collect();
    Ok(fingerprint_with_links(b"revival-content", encoding, &list))
}

/// A name that is one plain path segment: no separators, not "." or "..".
fn plain_segment(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', '\0'])
}

impl Entry {
    /// The playable movie files of this export, found in its `movie/`
    /// folders: (label, canonical path). A label or folder that is not a
    /// plain name, or a file that resolves outside the export, is skipped.
    pub fn movie_files(&self) -> Vec<(String, PathBuf)> {
        let Ok(root) = self.out_dir.canonicalize() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for m in &self.movies {
            if !plain_segment(&m.label) || !(m.rel_dir.is_empty() || plain_segment(&m.rel_dir)) {
                continue;
            }
            let folder = root.join(&m.rel_dir).join("movie");
            let Ok(list) = std::fs::read_dir(&folder) else {
                continue;
            };
            for item in list.flatten() {
                let path = item.path();
                if path.file_stem().and_then(|s| s.to_str()) != Some(m.label.as_str()) {
                    continue;
                }
                let Ok(real) = path.canonicalize() else {
                    continue;
                };
                if real.starts_with(&root) && std::fs::metadata(&real).is_ok_and(|md| md.is_file())
                {
                    found.push((m.label.clone(), real));
                    break;
                }
            }
        }
        found
    }

    /// True if this export lacks something only because a tool was missing
    /// or could not start (video without ffmpeg, Lingo without a working
    /// ProjectorRays), as with versions that did not bundle them. Exporting
    /// again repairs it; a failure with another cause would only repeat.
    pub fn made_without_tools(&self) -> bool {
        use std::io::Read;
        if !self.lingo_available
            || self
                .movies
                .iter()
                .any(|m| m.lingo.starts_with("failed") && m.lingo.contains("dyld"))
        {
            return true;
        }
        let Ok(root) = self.out_dir.canonicalize() else {
            return false;
        };
        self.movies.iter().any(|m| {
            if !(m.rel_dir.is_empty() || plain_segment(&m.rel_dir)) {
                return false;
            }
            let Ok(file) = root.join(&m.rel_dir).join("manifest.csv").canonicalize() else {
                return false;
            };
            let mut text = Vec::new();
            file.starts_with(&root)
                && std::fs::File::open(&file)
                    .and_then(|f| f.take(16 << 20).read_to_end(&mut text))
                    .is_ok()
                && String::from_utf8_lossy(&text).contains("ffmpeg was not found")
        })
    }

    pub fn source_exists(&self) -> bool {
        self.source.exists()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Library {
    pub entries: Vec<Entry>,
}

impl Library {
    /// Load the library at `file`, keeping only entries whose export folder
    /// is a directory strictly inside `root`. A missing file is an empty
    /// library; an unreadable one is moved aside (kept, not deleted) and the
    /// returned note says so.
    pub fn load(file: &Path, root: &Path) -> (Library, Option<String>) {
        let bytes = match std::fs::read(file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Library::default(), None);
            }
            Err(e) => {
                return (
                    Library::default(),
                    Some(format!("could not read the library: {e}")),
                );
            }
        };
        let mut lib: Library = match serde_json::from_slice(&bytes) {
            Ok(l) => l,
            Err(e) => {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let aside = file.with_extension(format!("json.bad-{secs}"));
                let note = match std::fs::rename(file, &aside) {
                    Ok(()) => format!(
                        "the library file was damaged ({e}); it was kept as {}",
                        aside.display()
                    ),
                    Err(re) => format!(
                        "the library file was damaged ({e}) and could not be moved aside ({re})"
                    ),
                };
                return (Library::default(), Some(note));
            }
        };
        let Ok(root) = root.canonicalize() else {
            return (Library::default(), None);
        };
        lib.entries.retain_mut(|e| match e.out_dir.canonicalize() {
            Ok(real) if real != root && real.starts_with(&root) && real.is_dir() => {
                e.out_dir = real;
                true
            }
            _ => false,
        });
        (lib, None)
    }

    /// Write the library atomically (a temporary file, then a rename).
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = file.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, file)
    }

    pub fn find(&self, fingerprint: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.fingerprint == fingerprint)
    }

    /// The entry whose input had this [`content_key`].
    pub fn find_content(&self, key: &str) -> Option<&Entry> {
        if key.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|e| e.content.as_deref() == Some(key))
    }

    /// The entry whose export folder holds `input` (after following links):
    /// adding an export back to the library opens that entry.
    pub fn owner_of(&self, input: &Path) -> Option<&Entry> {
        let input = input.canonicalize().ok()?;
        self.entries.iter().find(|e| {
            e.out_dir
                .canonicalize()
                .is_ok_and(|out| input.starts_with(out))
        })
    }

    pub fn by_id(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Add `entry`, replacing one with the same fingerprint; newest first.
    pub fn upsert(&mut self, entry: Entry) {
        self.entries.retain(|e| e.fingerprint != entry.fingerprint);
        self.entries.insert(0, entry);
    }

    /// Remove the entry with `id` from the library (its files stay).
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }
}
