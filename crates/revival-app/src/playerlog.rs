//! Error log for the player window. The player runs third-party code and the
//! movie's own Lingo, so what it sends is untrusted: each entry becomes one
//! sanitized, length-capped line, a call carries at most [`MAX_LINES`], and
//! the file is rotated (one old copy kept) once it passes a size cap.

use revival_core::text;
use std::io::Write;
use std::path::Path;

/// Characters kept per entry.
pub const MAX_LINE: usize = 2000;
/// Entries kept per call.
pub const MAX_LINES: usize = 50;

/// One log entry as written: newlines removed, invisible characters made
/// spaces, cut to [`MAX_LINE`] characters.
fn sanitize(line: &str) -> String {
    let flat: String = line
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    text::for_terminal(&flat, MAX_LINE)
}

/// Append `lines` (at most [`MAX_LINES`]) to the log at `path`, each
/// prefixed with the Unix time in seconds. Refuses to write through a symlink.
pub fn append(path: &Path, lines: &[String], max_bytes: u64) -> std::io::Result<()> {
    let clean: Vec<String> = lines.iter().take(MAX_LINES).map(|l| sanitize(l)).collect();
    write_lines(path, &clean, max_bytes)
}

fn write_lines(path: &Path, clean: &[String], max_bytes: u64) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_file() {
            return Err(std::io::Error::other(
                "the player log is not a regular file",
            ));
        }
        if meta.len() >= max_bytes {
            std::fs::rename(path, path.with_extension("log.1"))?;
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut out = String::new();
    for line in clean {
        out.push_str(&format!("{now} {line}\n"));
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    f.write_all(out.as_bytes())
}

/// Bytes the player may write to its log for one playback. Once spent, one
/// note is written and further lines are dropped, so a flood from a movie
/// cannot rotate its earlier entries (the first error) out of the log.
/// [`Budget::reset`] gives the next playback a fresh allowance.
pub struct Budget {
    full: u64,
    left: std::sync::Mutex<Option<u64>>,
}

impl Budget {
    pub fn new(bytes: u64) -> Self {
        Budget {
            full: bytes,
            left: std::sync::Mutex::new(Some(bytes)),
        }
    }

    pub fn reset(&self) {
        if let Ok(mut left) = self.left.lock() {
            *left = Some(self.full);
        }
    }
}

/// [`append`] within `budget`, charged for the bytes actually written. Lines
/// past [`MAX_LINES`] or past the budget are dropped (never the whole
/// batch); the first time the budget runs out a single note says so.
pub fn append_budgeted(
    budget: &Budget,
    path: &Path,
    lines: &[String],
    max_bytes: u64,
) -> std::io::Result<()> {
    let mut left = budget
        .left
        .lock()
        .map_err(|_| std::io::Error::other("player log budget poisoned"))?;
    let Some(remaining) = *left else {
        return Ok(());
    };
    let mut kept = Vec::new();
    let mut used = 0u64;
    let mut exhausted = false;
    for line in lines.iter().take(MAX_LINES) {
        let clean = sanitize(line);
        // timestamp (up to 20 digits), a space and the newline
        let cost = clean.len() as u64 + 22;
        if used + cost > remaining {
            exhausted = true;
            break;
        }
        used += cost;
        kept.push(clean);
    }
    if exhausted {
        kept.push("player log budget for this playback used up; later lines dropped".into());
        *left = None;
    } else {
        *left = Some(remaining - used);
    }
    write_lines(path, &kept, max_bytes)
}
