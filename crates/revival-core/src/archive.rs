//! Archives (StuffIt `.sit`/`.sea`, BinHex `.hqx`, Compact Pro `.cpt`, zip)
//! expanded with `unar` from The Unarchiver (LGPL), which parses these
//! hostile files in Objective-C. So it runs like ProjectorRays and ffmpeg
//! (see [`crate::decompiler`]):
//!
//! - only a trusted binary from a fixed place (`$REVIVAL_UNAR`, the copy
//!   bundled with the app, then Homebrew's `/opt/homebrew/bin/unar` and `/usr/local/bin/unar`; never
//!   `$PATH`);
//! - inside the deny-by-default sandbox: it reads the system, its own binary
//!   and a work directory holding a copy of the archive, writes only that
//!   work directory, and has no network;
//! - killed on timeout, or as soon as its output grows past the byte and
//!   file budget;
//! - its output is copied out under our own naming rules, without symlinks
//!   or overwriting, within the same budget.
//!
//! Only data forks are kept: unar writes resource forks as AppleDouble
//! `.rsrc` sidecars (`-forks skip` fails on some StuffIt 5 archives), and
//! those are left behind. Archives inside the archive are expanded once
//! more, next to themselves; deeper ones stay files.

use crate::decompiler::{
    Copy, Run, Watch, WorkDir, bundled_candidates, is_trusted_homebrew_binary, run_sandboxed,
};
use crate::error::{Error, Result};
use crate::paths::safe_file_stem;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where unar is looked for, after `$REVIVAL_UNAR` and the copy bundled with the
/// app. Never `$PATH`.
const CANDIDATES: &[&str] = &["/opt/homebrew/bin/unar", "/usr/local/bin/unar"];
/// Default budget for everything expanded from one archive.
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 100_000;

#[derive(Debug, Clone)]
pub struct Unarchiver {
    /// Canonical path of a trusted unar.
    pub binary: PathBuf,
    byte_limit: u64,
    file_limit: usize,
}

impl Unarchiver {
    fn new(binary: &Path) -> Option<Self> {
        let real = binary.canonicalize().ok()?;
        is_trusted_homebrew_binary(&real).then_some(Unarchiver {
            binary: real,
            byte_limit: MAX_BYTES,
            file_limit: MAX_FILES,
        })
    }

    /// A trusted unar: `$REVIVAL_UNAR`, the bundled one, then Homebrew's.
    pub fn locate() -> Option<Self> {
        let env = std::env::var_os("REVIVAL_UNAR").map(PathBuf::from);
        let mut list = bundled_candidates(std::env::current_exe().ok().as_deref(), "unar");
        list.extend(CANDIDATES.iter().map(PathBuf::from));
        let list: Vec<&Path> = list.iter().map(PathBuf::as_path).collect();
        Self::locate_from(env.as_deref(), &list)
    }

    /// `explicit` if given (and trusted), otherwise the first trusted
    /// candidate.
    pub fn locate_from(explicit: Option<&Path>, candidates: &[&Path]) -> Option<Self> {
        if let Some(p) = explicit {
            return Self::new(p);
        }
        candidates.iter().find_map(|p| Self::new(p))
    }

    /// Bytes and files allowed out of one archive (nested ones included).
    pub fn with_limits(mut self, bytes: u64, files: usize) -> Self {
        self.byte_limit = bytes;
        self.file_limit = files;
        self
    }

    /// Expand `archive` into `dest` (created if missing; existing files are
    /// never overwritten), then each archive found among the expanded files
    /// into a folder next to it, once. Returns the files written.
    pub fn extract(&self, archive: &Path, dest: &Path) -> Result<Vec<PathBuf>> {
        if !is_trusted_homebrew_binary(&self.binary) {
            return Err(Error::Tool(format!(
                "{} is not trusted",
                self.binary.display()
            )));
        }
        std::fs::create_dir_all(dest)?;
        let mut copy = Copy::new("unar", self.byte_limit, self.file_limit).for_archive();
        self.expand(archive, dest, &mut copy)?;
        let first: Vec<PathBuf> = copy.written.clone();
        for inner in first {
            if !matches!(
                crate::disc::detect(&inner),
                Ok(crate::disc::DiscKind::Archive(_))
            ) {
                continue;
            }
            let Some(target) = beside(&inner) else {
                continue;
            };
            if let Err(e) = self.expand(&inner, &target, &mut copy) {
                if copy.over_budget {
                    return Err(e);
                }
                // a damaged inner archive stays a plain file; only the
                // folder made for it here is removed
                copy.written.retain(|p| !p.starts_with(&target));
                let _ = std::fs::remove_dir_all(&target);
            }
        }
        Ok(copy.written)
    }

    /// One sandboxed run of unar on a copy of `archive`, its output copied
    /// into `dest`.
    fn expand(&self, archive: &Path, dest: &Path, copy: &mut Copy) -> Result<()> {
        let work = WorkDir::new("revival-unar")?;
        let (inbox, out) = (work.0.join("in"), work.0.join("out"));
        std::fs::create_dir(&inbox)?;
        std::fs::create_dir(&out)?;
        // unar uses the extension as a hint for some formats
        let ext = archive
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .filter(|e| e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
        let staged =
            inbox.join(ext.map_or_else(|| "archive".to_owned(), |e| format!("archive.{e}")));
        std::fs::copy(archive, &staged)?;
        let size = std::fs::metadata(&staged)?.len();
        let args: Vec<std::ffi::OsString> = [
            "-quiet",
            "-forks",
            "visible",
            "-no-quarantine",
            "-no-recursion",
            "-no-directory",
            "-force-skip",
            "-output-directory",
        ]
        .iter()
        .map(Into::into)
        .chain([out.clone().into_os_string(), staged.into_os_string()])
        .collect();
        let (bytes, entries) = copy.remaining();
        // two minutes plus ten seconds per megabyte, at most an hour
        let timeout = Duration::from_secs((120 + 10 * (size / 1_000_000)).min(3600));
        run_sandboxed(&Run {
            binary: &self.binary,
            args: &args,
            work: &work.0,
            extra_read: &[],
            timeout,
            shell_for_tests: false,
            tool: "unar",
            input: archive,
            watch: Some(Watch {
                dir: &out,
                bytes,
                // folders count too; AppleDouble sidecars may double the files
                entries: entries.saturating_mul(3),
            }),
        })
        .inspect_err(|e| {
            if e.to_string().contains("exceeds the limit") {
                copy.over_budget = true;
            }
        })?;
        copy.tree(&out, dest)
    }
}

/// A new folder next to `file` for its contents: `<name> contents`, or
/// with a number if that is taken.
fn beside(file: &Path) -> Option<PathBuf> {
    let dir = file.parent()?;
    let name = file.file_name()?.to_string_lossy().into_owned();
    (1..100)
        .map(|n| {
            let label = if n == 1 {
                format!("{name} contents")
            } else {
                format!("{name} contents {n}")
            };
            dir.join(safe_file_stem(&label))
        })
        .find(|p| std::fs::symlink_metadata(p).is_err())
}
