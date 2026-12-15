//! `revival`: command-line front end for revival-core.

use revival_core::container::{self, Endian};
use revival_core::decompiler::Decompiler;
use revival_core::export::Options;
use revival_core::paths::safe_file_stem;
use revival_core::pipeline::{self, Lingo};
use revival_core::text::{self, Encoding};
use revival_core::video::VideoConverter;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: revival <command> [<args>]

Revive Macromedia/Adobe Director works: unpack projectors, restore Lingo,
export media.

Commands:
  unpack <input> [-o <dir>]   Extract every movie and cast embedded in a
                              projector (.exe, .app, Mac OS 9 data fork,
                              MacBinary) or standalone file. Output goes to
                              <dir> (default: current directory); existing
                              files are never overwritten.
  export <input> [-o <dir>] [--encoding <label>] [--no-lingo]
         [--no-linked] [--no-video]
                              <input> is a projector, movie or cast, a folder
                              (exported as one project: its loose movies, or
                              else one projector) or a CD/disk image (.iso,
                              .toast, .cdr, .dmg; mounted read-only).
                              Export the bitmaps (PNG), text (UTF-8), sounds
                              (WAV), palettes (ACT) and original media files
                              of every movie in <input>, with a manifest.csv
                              listing every cast member, and restore its Lingo
                              source and an editable movie into lingo/ with
                              ProjectorRays (sandboxed). <dir> must not hold
                              a previous export. --encoding sets the text
                              encoding (e.g. big5, shift_jis, macintosh,
                              windows-1252); the default follows the platform
                              the movie was made on. Media linked to external
                              files is looked for next to <input> and
                              exported into linked/ (sounds as WAV, video as
                              H.264 MP4 through a sandboxed ffmpeg);
                              --no-linked only lists their paths, --no-video
                              skips the video conversion.

Environment:
  REVIVAL_PROJECTORRAYS       Path to the projectorrays binary (otherwise
                              looked up next to revival, in an app bundle's
                              Resources, or in vendor/; never on PATH)
  REVIVAL_FFMPEG              Path to ffmpeg for linked video (otherwise
                              /opt/homebrew/bin or /usr/local/bin; never
                              PATH). It must not be writable by others.

Options:
  -h, --help       Show this help
  -V, --version    Show the version
";

enum Action {
    Help,
    Version,
    Unpack { input: PathBuf, out_dir: PathBuf },
    Export(Io),
}

fn utf8(arg: &OsString) -> Result<&str, String> {
    arg.to_str()
        .ok_or_else(|| format!("argument is not valid UTF-8: {}", arg.to_string_lossy()))
}

/// Parsed `<input> [-o <dir>]` plus the export flags.
struct Io {
    input: PathBuf,
    out_dir: PathBuf,
    encoding: Option<&'static Encoding>,
    lingo: bool,
    linked: bool,
    video: bool,
}

/// `<input> [-o <dir>]`, plus `--encoding <label>`, `--no-lingo`,
/// `--no-linked` and `--no-video` when allowed.
fn parse_io(command: &str, args: &[OsString], allow_export_flags: bool) -> Result<Io, String> {
    let mut input = None;
    let mut io = Io {
        input: PathBuf::new(),
        out_dir: PathBuf::from("."),
        encoding: None,
        lingo: true,
        linked: true,
        video: true,
    };
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        if allow_export_flags && a == "--no-lingo" {
            io.lingo = false;
        } else if allow_export_flags && a == "--no-linked" {
            io.linked = false;
        } else if allow_export_flags && a == "--no-video" {
            io.video = false;
        } else if a == "-o" || a == "--output" {
            io.out_dir = rest.next().ok_or("-o needs a directory")?.into();
        } else if allow_export_flags && a == "--encoding" {
            let label = utf8(rest.next().ok_or("--encoding needs a label")?)?;
            io.encoding = Some(
                text::encoding_for_label(label)
                    .ok_or_else(|| format!("unknown encoding: {label}"))?,
            );
        } else if input.is_none() {
            input = Some(PathBuf::from(a));
        } else {
            return Err(format!("unexpected argument: {}", a.to_string_lossy()));
        }
    }
    io.input = input.ok_or(format!("{command} needs an input file"))?;
    Ok(io)
}

fn parse(args: &[OsString]) -> Result<Action, String> {
    let Some(first) = args.first() else {
        return Err("no command given".to_owned());
    };
    match utf8(first)? {
        "-h" | "--help" => Ok(Action::Help),
        "-V" | "--version" => Ok(Action::Version),
        "unpack" => {
            let io = parse_io("unpack", &args[1..], false)?;
            Ok(Action::Unpack {
                input: io.input,
                out_dir: io.out_dir,
            })
        }
        "export" => Ok(Action::Export(parse_io("export", &args[1..], true)?)),
        other => Err(format!("unknown command or option: {other}")),
    }
}

fn input_stem(input: &Path) -> String {
    safe_file_stem(&input.file_stem().unwrap_or_default().to_string_lossy())
}

/// Returns the number of movies that failed.
fn unpack(input: &Path, out_dir: &Path) -> Result<usize, String> {
    let c = container::open(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let found = container::movies(&c);
    if found.is_empty() {
        return Err(format!(
            "{}: no Director movie or cast found",
            input.display()
        ));
    }
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let stem = input_stem(input);
    let mut failed = 0;
    for (i, e) in found.iter().enumerate() {
        let target = out_dir.join(format!("{stem}_{}.{}", i + 1, e.kind.extension()));
        let result = container::extract(&c.data, e)
            .map_err(|err| err.to_string())
            .and_then(|bytes| {
                // create_new: never overwrite an existing file
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                    .map_err(|err| match err.kind() {
                        std::io::ErrorKind::AlreadyExists => {
                            "output file exists; not overwritten".to_owned()
                        }
                        _ => err.to_string(),
                    })?;
                f.write_all(&bytes).map_err(|err| err.to_string())
            });
        let endian = if e.endian == Endian::Big {
            "big-endian"
        } else {
            "little-endian"
        };
        match result {
            Ok(()) => println!("{}\t{:?} {endian} @{}", target.display(), e.kind, e.offset),
            Err(msg) => {
                failed += 1;
                eprintln!(
                    "revival: {} (movie at offset {}): {}",
                    target.display(),
                    e.offset,
                    text::for_terminal(&msg, 4000)
                );
            }
        }
    }
    Ok(failed)
}

/// Export every movie in `input` through the shared pipeline and print one
/// line per movie. Returns the number of movies not fully exported.
fn export_all(io: &Io) -> Result<usize, String> {
    let (input, out_dir) = (io.input.as_path(), io.out_dir.as_path());
    let decompiler = if io.lingo { Decompiler::locate() } else { None };
    if io.lingo && decompiler.is_none() {
        eprintln!(
            "revival: warning: Lingo not restored: ProjectorRays not found (run scripts/build_projectorrays.sh or set REVIVAL_PROJECTORRAYS)"
        );
    }
    let video = if io.linked && io.video {
        VideoConverter::locate()
    } else {
        None
    };
    if io.linked && io.video && video.is_none() {
        eprintln!(
            "revival: note: linked video will not be converted: no trusted ffmpeg (run scripts/build_media_tools.sh, install it with Homebrew, or set REVIVAL_FFMPEG)"
        );
    }
    // a file, a folder (one project) or a disc image (mounted read-only
    // until the export is done)
    let source = pipeline::open_source(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let options = Options {
        encoding: io.encoding,
        ..Options::default()
    };
    let linking = io.linked.then_some(pipeline::Linking { root: None, video });
    let summary = source
        .export(out_dir, &options, decompiler, linking)
        .map_err(|e| format!("{}: {e}", input.display()))?;
    for m in &summary.movies {
        let lingo_note = match &m.lingo {
            Lingo::Off => String::new(),
            Lingo::Restored(n) => format!(", {n} Lingo scripts"),
            Lingo::Failed(e) => format!(", Lingo NOT restored ({e})"),
        };
        match &m.outcome {
            Ok(r) => println!(
                "{}",
                text::for_terminal(
                    &format!(
                        "{}: {} exported, {} unsupported, {} skipped, {} failed{lingo_note} (manifest: {})",
                        m.label,
                        r.exported,
                        r.unsupported,
                        r.skipped,
                        r.failed,
                        m.dir.join("manifest.csv").display()
                    ),
                    4000
                )
            ),
            Err(msg) => eprintln!("revival: {}: {}", m.label, text::for_terminal(msg, 4000)),
        }
    }
    let exported_any = summary.movies.iter().any(|m| m.outcome.is_ok());
    match &summary.viewer {
        Ok(page) => println!("viewer: {}", page.display()),
        Err(why) if exported_any => {
            eprintln!(
                "revival: viewer not written: {}",
                text::for_terminal(why, 4000)
            );
        }
        Err(_) => {}
    }
    Ok(summary.failed())
}

fn finish(result: Result<usize, String>) -> ExitCode {
    match result {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(msg) => {
            eprintln!("revival: {}", text::for_terminal(&msg, 4000));
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse(&args) {
        Ok(Action::Help) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Action::Version) => {
            println!("revival {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Action::Unpack { input, out_dir }) => finish(unpack(&input, &out_dir)),
        Ok(Action::Export(io)) => finish(export_all(&io)),
        Err(msg) => {
            eprintln!("revival: {}\n\n{USAGE}", text::for_terminal(&msg, 4000));
            ExitCode::from(2)
        }
    }
}
