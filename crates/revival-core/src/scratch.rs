//! Temporary folders that are removed, with everything in them, when their
//! guard is dropped (also when an error unwinds the work that made them).

use crate::error::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A fresh folder under the system temporary directory, named
/// `<prefix>-<pid>-<n>-<nanos>`, in canonical form (the sandbox matches real
/// paths: /var -> /private/var). Removed when dropped.
#[derive(Debug)]
pub struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(prefix: &str) -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{n}-{nanos}", std::process::id()));
        std::fs::create_dir(&dir)?;
        // removed again by the guard if canonicalising fails
        let mut guard = Scratch(dir);
        guard.0 = guard.0.canonicalize()?;
        Ok(guard)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
