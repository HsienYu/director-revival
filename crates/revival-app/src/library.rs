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
