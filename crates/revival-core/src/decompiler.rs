//! ProjectorRays (MPL-2.0) as an untrusted subprocess.
//!
//! ProjectorRays parses the same hostile files we do, in C++, and names its
//! output after cast and script names from the file. So it runs:
//! - inside `sandbox-exec` on macOS with a deny-by-default profile: it may
//!   execute only itself, read only system libraries, its own binary and a
//!   fresh work directory holding a copy of the input, write only to that
//!   work directory, and has no network access (it is built with mpg123
//!   linked statically, so it needs nothing from Homebrew);
//! - in its own process group, killed as a group when it exceeds the timeout;
//! - with stdout/stderr capped, and its output copied out afterwards under
//!   our own naming rules ([`safe_file_stem`] per path component, symlinks
//!   skipped, no overwrite) within a byte and file budget.
//!
//! The binary is found only in fixed places (never by walking up the
//! directory tree or along `$PATH`) and must not be writable by others.

use crate::error::{Error, Result};
use crate::paths::safe_file_stem;
use crate::text::for_terminal;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
/// Read-only system locations the (statically linked) decompiler needs:
/// system libraries and the dyld shared cache. No user data, no Homebrew.
const SYSTEM_READ: &[&str] = &["/usr/lib", "/System", "/private/var/db/dyld"];
/// Extra allowances for tests whose fake decompilers are /bin/sh scripts.
const TEST_SHELL: &[&str] = &["/bin", "/usr/bin", "/private/etc"];
/// Captured stdout/stderr per stream.
const MAX_STREAM_BYTES: u64 = 1024 * 1024;
const MAX_OUTPUT_FILES: usize = 100_000;

#[derive(Debug, Clone)]
pub struct Decompiler {
    pub binary: PathBuf,
    pub timeout: Duration,
    /// Total bytes of output accepted from one run.
    pub output_limit: u64,
    /// See [`Decompiler::allow_shell_for_tests`].
    shell_for_tests: bool,
}

/// A work directory removed when dropped.
pub(crate) use crate::scratch::Scratch as WorkDir;

fn sbpl_string(p: &Path) -> String {
    format!(
        "\"{}\"",
        p.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    )
}

/// `(literal ...)` for every ancestor of `p`: resolving a path stats each
/// component, so metadata access is granted along these paths only.
fn ancestors(p: &Path) -> String {
    p.ancestors()
        .skip(1)
        .map(|a| format!(" (literal {})", sbpl_string(a)))
        .collect()
}

/// Deny-by-default sandbox profile for one run: execute only the decompiler,
/// read only system libraries and the work directory, write only the work
/// directory, no network, no other processes. Kernel parameters are
/// readable (language runtimes query page sizes) except those that identify
/// the machine, which could otherwise be written into a shared export.
pub(crate) fn sandbox_profile(
    binary: &Path,
    work: &Path,
    shell_for_tests: bool,
    extra_read: &[PathBuf],
) -> String {
    let (bin, work_s) = (sbpl_string(binary), sbpl_string(work));
    let mut system: String = SYSTEM_READ
        .iter()
        .map(|p| format!(" (subpath \"{p}\")"))
        .collect();
    // read-only trees a tool needs besides the system, e.g. Homebrew's
    // libraries for ffmpeg; their ancestors get metadata access below
    let mut extra_meta = String::new();
    for p in extra_read {
        let _ =
            std::fmt::Write::write_fmt(&mut system, format_args!(" (subpath {})", sbpl_string(p)));
        extra_meta.push_str(&ancestors(p));
    }
    let mut profile = format!(
        "(version 1)(deny default)\n\
         (allow process-exec (literal {bin}))\n\
         (allow file-read* (literal {bin}) (subpath {work_s}){system} (literal \"/\") \
         (literal \"/dev/null\") (literal \"/dev/urandom\"))\n\
         (allow file-read-metadata (literal {bin}) (subpath {work_s}){system}{}{}{extra_meta} (literal \"/dev/null\"))\n\
         (allow file-write* (subpath {work_s}) (literal \"/dev/null\"))\n\
         (allow sysctl-read)\
         (deny sysctl-read (sysctl-name \"kern.hostname\") (sysctl-name \"kern.bootsessionuuid\") \
         (sysctl-name \"kern.uuid\"))\n\
         (deny network*)",
        ancestors(binary),
        ancestors(work)
    );
    if shell_for_tests {
        let shell: String = TEST_SHELL
            .iter()
            .map(|p| format!(" (subpath \"{p}\")"))
            .collect();
        let _ = std::fmt::Write::write_fmt(
            &mut profile,
            format_args!(
                "\n(allow process-fork)(allow process-exec{shell})\
                 (allow file-read*{shell} (literal \"/dev/zero\"))(allow file-read-metadata{shell})"
            ),
        );
    }
    profile
}

#[cfg(unix)]
fn trusted_owner(uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let ours = std::env::current_exe()
        .ok()
        .and_then(|e| std::fs::metadata(e).ok())
        .map(|m| m.uid());
    uid == 0 || Some(uid) == ours
}

/// A binary we are willing to run. On its canonical path: the file is a
/// regular file owned by root or by the owner of the running program and not
/// writable by group or others; every directory above it is owned by root or
/// that same user, is not writable by others unless sticky (like /tmp), and
/// is group-writable only if owned by root (like /Applications).
pub fn is_trusted_binary(path: &Path) -> bool {
    trusted_binary(path, false)
}

/// macOS's `admin` group.
#[cfg(unix)]
const ADMIN_GID: u32 = 80;

/// [`is_trusted_binary`], except that folders writable by the `admin`
/// group also pass. Homebrew keeps its Cellar group-writable by admin; on a
/// personal Mac that group is the machine's administrators. Used for tools
/// installed with Homebrew (ffmpeg), not for ProjectorRays.
pub fn is_trusted_homebrew_binary(path: &Path) -> bool {
    trusted_binary(path, true)
}

/// Where a tool shipped with the program `exe` is: next to it (in the app
/// bundle's `Contents/MacOS`), or in the development `vendor/` folder.
pub fn bundled_candidates(exe: Option<&Path>, name: &str) -> Vec<PathBuf> {
    exe.and_then(Path::parent).map_or_else(Vec::new, |dir| {
        vec![
            dir.join(name),
            dir.join("../../vendor/media-tools/bin").join(name),
        ]
    })
}

fn trusted_binary(path: &Path, admin_group_ok: bool) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let Ok(real) = path.canonicalize() else {
            return false;
        };
        let Ok(meta) = std::fs::metadata(&real) else {
            return false;
        };
        if !meta.is_file() || meta.permissions().mode() & 0o022 != 0 || !trusted_owner(meta.uid()) {
            return false;
        }
        real.ancestors().skip(1).all(|dir| {
            let Ok(m) = std::fs::metadata(dir) else {
                return false;
            };
            let mode = m.permissions().mode();
            let sticky = mode & 0o1000 != 0;
            trusted_owner(m.uid())
                && (mode & 0o002 == 0 || sticky)
                && (mode & 0o020 == 0
                    || m.uid() == 0
                    || sticky
                    || (admin_group_ok && m.gid() == ADMIN_GID))
        })
    }
    #[cfg(not(unix))]
    {
        let _ = admin_group_ok;
        path.is_file()
    }
}

impl Decompiler {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Decompiler {
            binary: binary.into(),
            timeout: Duration::from_secs(300),
            output_limit: 4 * 1024 * 1024 * 1024,
            shell_for_tests: false,
        }
    }

    /// Let the sandboxed process run `/bin/sh` and the tools in `/bin` and
    /// `/usr/bin`. Only for tests whose fake decompilers are shell scripts;
    /// the real ProjectorRays needs none of this, so never use it otherwise.
    pub fn allow_shell_for_tests(mut self) -> Self {
        self.shell_for_tests = true;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_output_limit(mut self, bytes: u64) -> Self {
        self.output_limit = bytes;
        self
    }

    /// Find ProjectorRays: `$REVIVAL_PROJECTORRAYS`, else next to the running
    /// executable, in an app bundle's `Resources`, or in the development
    /// `vendor/projectorrays/bin` two levels above `target/<profile>/`.
    pub fn locate() -> Option<Self> {
        let explicit = std::env::var_os("REVIVAL_PROJECTORRAYS").map(PathBuf::from);
        let exe = std::env::current_exe().ok();
        Self::locate_from(explicit.as_deref(), exe.as_deref())
    }

    /// [`locate`](Self::locate) with its inputs made explicit (for tests).
    pub fn locate_from(explicit: Option<&Path>, exe: Option<&Path>) -> Option<Self> {
        if let Some(p) = explicit {
            // an explicit setting wins, but only if it names a trusted file
            return is_trusted_binary(p).then(|| Decompiler::new(p));
        }
        let dir = exe?.parent()?;
        let candidates = [
            dir.join("projectorrays"),
            dir.join("../Resources/projectorrays"),
            dir.join("../../vendor/projectorrays/bin/projectorrays"),
        ];
        candidates
            .into_iter()
            .find(|p| is_trusted_binary(p))
            .map(Decompiler::new)
    }

    /// Unprotect/decompress `input` and dump its Lingo; the results are copied
    /// into `dest`. Returns the paths written.
    pub fn decompile(&self, input: &Path, dest: &Path) -> Result<Vec<PathBuf>> {
        if !self.binary.is_file() {
            return Err(Error::Tool(format!(
                "ProjectorRays not found at {}",
                self.binary.display()
            )));
        }
        let binary = self.binary.canonicalize()?;
        // checked again here, immediately before running it
        if !is_trusted_binary(&binary) {
            return Err(Error::Tool(format!(
                "{} is not trusted (writable by others, or owned by another user)",
                binary.display()
            )));
        }
        let work = WorkDir::new("revival-pr")?;
        let (inbox, out) = (work.0.join("in"), work.0.join("out"));
        std::fs::create_dir(&inbox)?;
        std::fs::create_dir(&out)?;
        // the sandbox reads only inside the work directory, so copy the input in
        let name = safe_file_stem(&input.file_name().unwrap_or_default().to_string_lossy());
        let staged = inbox.join(name);
        std::fs::copy(input, &staged)?;
        let args: Vec<std::ffi::OsString> = vec![
            "decompile".into(),
            staged.into_os_string(),
            "-o".into(),
            out.clone().into_os_string(),
            "--dump-scripts".into(),
        ];
        run_sandboxed(&Run {
            binary: &binary,
            args: &args,
            work: &work.0,
            extra_read: &[],
            timeout: self.timeout,
            shell_for_tests: self.shell_for_tests,
            tool: "ProjectorRays",
            input,
            watch: None,
        })?;
        let mut copy = Copy::new("decompiler", self.output_limit, MAX_OUTPUT_FILES);
        copy.tree(&out, dest)?;
        Ok(copy.written)
    }
}

/// One sandboxed run of a trusted tool.
pub(crate) struct Run<'r> {
    pub binary: &'r Path,
    pub args: &'r [std::ffi::OsString],
    /// The only writable place, and the working directory.
    pub work: &'r Path,
    pub extra_read: &'r [PathBuf],
    pub timeout: Duration,
    pub shell_for_tests: bool,
    /// Name in messages ("ProjectorRays", "ffmpeg").
    pub tool: &'r str,
    /// The file being processed, for messages.
    pub input: &'r Path,
    /// Kill the tool once this folder grows past a budget.
    pub watch: Option<Watch<'r>>,
}

/// An output budget enforced while a tool runs.
pub(crate) struct Watch<'r> {
    pub dir: &'r Path,
    pub bytes: u64,
    /// Files and folders.
    pub entries: usize,
}

/// How often a watched folder is measured.
const WATCH_EVERY: Duration = Duration::from_millis(200);

/// Is the tree under `dir` within `bytes` and `entries`? Symlinks are not
/// followed; the walk stops as soon as a limit is passed.
fn within(dir: &Path, bytes: u64, entries: usize) -> bool {
    let (mut total, mut count) = (0u64, 0usize);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in list.flatten() {
            count += 1;
            if let Ok(m) = std::fs::symlink_metadata(e.path()) {
                if m.is_dir() {
                    stack.push(e.path());
                } else {
                    total = total.saturating_add(m.len());
                }
            }
            if count > entries || total > bytes {
                return false;
            }
        }
    }
    true
}

/// Kill the process group led by `child`, then the child itself.
fn kill_group(child: &mut std::process::Child) {
    let _ = Command::new("/bin/kill")
        .arg("-KILL")
        .arg(format!("-{}", child.id()))
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Run `r.binary` under `sandbox-exec` with the deny-by-default profile, in
/// its own process group, killed as a group on timeout, with stdout and
/// stderr capped. Fails on a non-zero exit with the last line of stderr.
pub(crate) fn run_sandboxed(r: &Run) -> Result<()> {
    let binary = r.binary;
    let mut cmd = if Path::new(SANDBOX_EXEC).is_file() {
        let mut c = Command::new(SANDBOX_EXEC);
        c.arg("-p")
            .arg(sandbox_profile(
                binary,
                r.work,
                r.shell_for_tests,
                r.extra_read,
            ))
            .arg(binary);
        c
    } else if std::env::var("REVIVAL_ALLOW_UNSANDBOXED").as_deref() == Ok("1") {
        Command::new(binary)
    } else {
        return Err(Error::Tool(format!(
            "sandbox-exec is unavailable; set REVIVAL_ALLOW_UNSANDBOXED=1 to run {} without it",
            r.tool
        )));
    };
    cmd.args(r.args);
    cmd.current_dir(r.work)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd
        .spawn()
        .map_err(|e| Error::Tool(format!("cannot start {}: {e}", binary.display())))?;
    let drain = |rd: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut rd) = rd {
                // keep at most the cap, then discard the rest so the child never blocks
                let _ = (&mut rd).take(MAX_STREAM_BYTES).read_to_end(&mut buf);
                let _ = std::io::copy(&mut rd, &mut std::io::sink());
            }
            buf
        })
    };
    let out_thread = drain(
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let err_thread = drain(
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let start = Instant::now();
    let mut measured = start;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > r.timeout {
            // kill the whole process group, including anything it spawned
            kill_group(&mut child);
            return Err(Error::Tool(format!(
                "timed out after {:?} on {}",
                r.timeout,
                r.input.display()
            )));
        }
        if let Some(w) = &r.watch
            && measured.elapsed() >= WATCH_EVERY
        {
            measured = Instant::now();
            if !within(w.dir, w.bytes, w.entries) {
                kill_group(&mut child);
                return Err(Error::Tool(format!(
                    "{} output exceeds the limit ({} bytes, {} files) on {}",
                    r.tool,
                    w.bytes,
                    w.entries,
                    r.input.display()
                )));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _stdout = out_thread.join().unwrap_or_default();
    let stderr = String::from_utf8_lossy(&err_thread.join().unwrap_or_default()).into_owned();
    if !status.success() {
        let msg = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("no message");
        return Err(Error::Tool(format!(
            "failed ({status}) on {}: {}",
            r.input.display(),
            for_terminal(msg, 300)
        )));
    }
    Ok(())
}

/// Deepest folder nesting copied out.
const MAX_COPY_DEPTH: usize = 64;

/// AppleDouble header: a resource fork or Finder info written beside a
/// file (`._name`, `name.rsrc`), not a file of its own.
const APPLE_DOUBLE: [u8; 4] = [0x00, 0x05, 0x16, 0x07];

/// Copy regular files out of the work directory within a budget, sanitising
/// every path component and never following symlinks or overwriting files.
pub(crate) struct Copy {
    pub(crate) written: Vec<PathBuf>,
    bytes: u64,
    limit: u64,
    max_files: usize,
    /// Name in messages.
    what: &'static str,
    /// For archives: skip AppleDouble sidecars and `__MACOSX`, and give a
    /// name that collides after sanitising a numbered suffix instead of
    /// failing.
    archive: bool,
    /// The budget was exceeded (the error that follows is not the input's
    /// fault alone).
    pub(crate) over_budget: bool,
}

impl Copy {
    pub(crate) fn new(what: &'static str, limit: u64, max_files: usize) -> Self {
        Copy {
            written: Vec::new(),
            bytes: 0,
            limit,
            max_files,
            what,
            archive: false,
            over_budget: false,
        }
    }

    pub(crate) fn for_archive(mut self) -> Self {
        self.archive = true;
        self
    }

    /// Bytes and files still allowed.
    pub(crate) fn remaining(&self) -> (u64, usize) {
        (
            self.limit.saturating_sub(self.bytes),
            self.max_files.saturating_sub(self.written.len()),
        )
    }

    pub(crate) fn tree(&mut self, src: &Path, dest: &Path) -> Result<()> {
        self.tree_at(src, dest, 0)
    }

    fn exceeded(&mut self) -> Error {
        self.over_budget = true;
        Error::Tool(format!(
            "{} output exceeds the limit ({} bytes, {} files)",
            self.what, self.limit, self.max_files
        ))
    }

    fn tree_at(&mut self, src: &Path, dest: &Path, depth: usize) -> Result<()> {
        if depth > MAX_COPY_DEPTH {
            return Err(Error::Tool(format!(
                "{} output is nested more than {MAX_COPY_DEPTH} folders deep",
                self.what
            )));
        }
        let mut entries: Vec<_> = std::fs::read_dir(src)?.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let meta = std::fs::symlink_metadata(e.path())?;
            let raw_name = e.file_name();
            if self.archive && meta.is_dir() && raw_name == "__MACOSX" {
                continue;
            }
            let mut target = dest.join(safe_file_stem(&raw_name.to_string_lossy()));
            if meta.is_dir() {
                if self.archive && target.exists() && !target.is_dir() {
                    target = unused(&target)?;
                }
                self.tree_at(&e.path(), &target, depth + 1)?;
            } else if meta.is_file() {
                if self.archive && is_apple_double(&e.path()) {
                    continue;
                }
                self.bytes = self.bytes.saturating_add(meta.len());
                if self.bytes > self.limit || self.written.len() >= self.max_files {
                    return Err(self.exceeded());
                }
                std::fs::create_dir_all(dest)?;
                if self.archive && std::fs::symlink_metadata(&target).is_ok() {
                    target = unused(&target)?;
                }
                let mut from = std::fs::File::open(e.path())?;
                let mut to = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                std::io::copy(&mut from, &mut to)?;
                self.written.push(target);
            }
        }
        Ok(())
    }
}

fn is_apple_double(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok_and(|()| magic == APPLE_DOUBLE)
}

/// `target` with `_2`, `_3`, ... before its extension: the first name not
/// yet taken.
fn unused(target: &Path) -> Result<PathBuf> {
    let stem = target
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let ext = target
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..1000)
        .map(|n| target.with_file_name(format!("{stem}_{n}{ext}")))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .ok_or_else(|| Error::Tool(format!("too many files named {}", target.display())))
}
