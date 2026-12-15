//! Linked video (QuickTime, AVI, ...) to H.264 MP4 for browsers, through
//! ffmpeg. ffmpeg parses hostile files, so it runs like ProjectorRays (see
//! [`crate::decompiler`]): only a trusted binary from a fixed place (folders
//! writable by the admin group, as in Homebrew's Cellar, are accepted), inside a
//! deny-by-default sandbox that may read the system, the binary's own
//! installation tree (its libraries) and a work directory holding a copy of
//! the input, write only that work directory, with no network; killed on
//! timeout. The result is copied out without overwriting anything.

use crate::decompiler::{
    Run, WorkDir, bundled_candidates, is_trusted_homebrew_binary, run_sandboxed,
};
use crate::error::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where ffmpeg is looked for, after `$REVIVAL_FFMPEG` and the copy bundled with the
/// app. Never `$PATH`.
const CANDIDATES: &[&str] = &["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"];

#[derive(Debug, Clone)]
pub struct VideoConverter {
    /// Canonical path of a trusted ffmpeg.
    pub binary: PathBuf,
    /// Read-only tree holding its libraries (Homebrew's prefix).
    prefix: PathBuf,
}

/// The installation tree to allow reading: the Homebrew or /usr/local
/// prefix the binary lives in, else its own folder.
fn prefix_of(binary: &Path) -> PathBuf {
    for p in ["/opt/homebrew", "/usr/local"] {
        if binary.starts_with(p) {
            return PathBuf::from(p);
        }
    }
    binary
        .parent()
        .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
}

impl VideoConverter {
    fn new(binary: &Path) -> Option<Self> {
        let real = binary.canonicalize().ok()?;
        is_trusted_homebrew_binary(&real).then(|| VideoConverter {
            prefix: prefix_of(&real),
            binary: real,
        })
    }

    /// A trusted ffmpeg: `$REVIVAL_FFMPEG`, the bundled one, then Homebrew's.
    pub fn locate() -> Option<Self> {
        let env = std::env::var_os("REVIVAL_FFMPEG").map(PathBuf::from);
        let mut list = bundled_candidates(std::env::current_exe().ok().as_deref(), "ffmpeg");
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

    /// Convert `input` to an H.264/AAC MP4 at `dest` (which must not exist).
    pub fn convert(&self, input: &Path, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Err(Error::Tool(format!(
                "{} exists; not overwritten",
                dest.display()
            )));
        }
        if !is_trusted_homebrew_binary(&self.binary) {
            return Err(Error::Tool(format!(
                "{} is not trusted",
                self.binary.display()
            )));
        }
        let size = std::fs::metadata(input)?.len();
        let work = WorkDir::new("revival-pr")?;
        let ext = input
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .filter(|e| e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "mov".into());
        let staged = work.0.join(format!("in.{ext}"));
        std::fs::copy(input, &staged)?;
        let out = work.0.join("out.mp4");
        let args: Vec<std::ffi::OsString> =
            ["-hide_banner", "-nostdin", "-loglevel", "error", "-i"]
                .iter()
                .map(Into::into)
                .chain([staged.clone().into_os_string()])
                .chain(
                    [
                        "-map",
                        "0:v:0",
                        "-map",
                        "0:a?",
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-crf",
                        "20",
                        // a keyframe every 12 frames: loops and reverse play seek often
                        "-g",
                        "12",
                        "-pix_fmt",
                        "yuv420p",
                        "-c:a",
                        "aac",
                        "-movflags",
                        "+faststart",
                        "-f",
                        "mp4",
                    ]
                    .iter()
                    .map(Into::into),
                )
                .chain([out.clone().into_os_string()])
                .collect();
        // two minutes plus twenty seconds per megabyte, at most two hours
        let timeout = Duration::from_secs((120 + 20 * (size / 1_000_000)).min(7200));
        run_sandboxed(&Run {
            binary: &self.binary,
            args: &args,
            work: &work.0,
            extra_read: std::slice::from_ref(&self.prefix),
            timeout,
            shell_for_tests: false,
            tool: "ffmpeg",
            input,
            watch: None,
        })?;
        let meta = std::fs::symlink_metadata(&out)
            .map_err(|_| Error::Tool(format!("ffmpeg wrote no video for {}", input.display())))?;
        let limit = size.saturating_mul(4).saturating_add(64 * 1024 * 1024);
        if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
            return Err(Error::Tool(format!(
                "ffmpeg output for {} is empty or too large",
                input.display()
            )));
        }
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut from = std::fs::File::open(&out)?;
        let mut to = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)?;
        std::io::copy(&mut from, &mut to)?;
        Ok(())
    }
}
