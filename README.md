# Director Revival

A tool that revives Macromedia/Adobe Director works (projectors for Mac OS 9, Mac OS X and Windows, `.dir`/`.dxr`/`.dcr` movies and casts). It restores the Lingo source, exports the media with a browsable viewer, plays the movies again in a desktop app, and exports them as a static website that plays in any browser. v1 is a macOS desktop app plus a command-line tool.

## Layout

| Path | Purpose |
|---|---|
| `experiments/` | Spikes (register in `experiments/README.md`) |
| `samples/` | Local sample works and their exports; gitignored, never committed |

## Build and test

Requires Rust 1.100.0 (pinned in `rust-toolchain.toml`).

```
cargo build --workspace
cargo test --workspace                              # samples skipped if absent
REVIVAL_REQUIRE_SAMPLES=1 cargo test --workspace    # fail if any test data is missing:
                                                    #   samples/, fixtures, corpora, ProjectorRays
scripts/fetch_fixtures.sh                           # D4-D12 test projectors (unpacker.py, MIT)
scripts/fetch_corpora.sh                            # 312 licensed test movies (MIT/GPL-2.0)
scripts/build_media_tools.sh                        # pinned ffmpeg, unar and mpg123 builds
scripts/build_projectorrays.sh                      # pinned ProjectorRays build
```

## Usage

```
revival unpack "<projector or movie>" -o <dir>        # extract embedded movies/casts
revival export "<projector or movie>" -o <dir>        # PNG/TXT/WAV/ACT + manifest.csv
revival export "<...>" -o <dir> --encoding big5       # text made on a Chinese system
```

`export` writes `bitmaps/`, `text/`, `sounds/`, `palettes/` and `original/` per cast library, plus `manifest.csv` with one row per member and its status: exported, unsupported (with the reason, e.g. a linked external file's original path), skipped, or failed. With ProjectorRays available it also writes `lingo/`: the decompiled Lingo source and an editable `.dir` movie. ProjectorRays also decompresses Shockwave movies (.dcr) before export. Use `--no-lingo` to skip this step.

### Desktop app

`crates/revival-app` is a macOS app (Tauri 2, Apple Silicon) with an English interface. You drop a Director file on it, or choose one, and it exports into `~/Documents/Director Revival/<name>/`. It then offers Play, Open Viewer and Show in Finder. ProjectorRays, ffmpeg and unar ship inside the app: it needs nothing from Homebrew and targets macOS 13 and later.

- **Library**: every export is remembered in `~/Library/Application Support/local.directorrevival.app/library.json` and listed when the app starts. Adding the same work again shows its existing export instead of creating `<name> (2)`: the same file (same bytes, same encoding), the same movies in another wrapper (the projector alone, a folder, disc image or archive holding it; compared by the content of the movies it would export, not by names), or a folder inside an existing export. Other folders inside `~/Documents/Director Revival` are refused. "Re-export" exports it again into the same folder; "Remove from Library" also moves its export folder to the Trash (never the original work). An export made by an older version without the video or Lingo tools is marked, and is repaired by Re-export or by adding the work again. The library file is checked again on every start: only folders inside `~/Documents/Director Revival` are accepted.
- **Folders, discs and linked media**: drop a single file, a whole folder, or a CD/disk image (`.iso`, `.toast`, `.cdr`, `.dmg`; mounted read-only and detached after the export). A folder or disc is one project: its loose movies are exported (or, without any, one projector, Mac first), each into its own subfolder with one viewer. Media a movie keeps in external files is found next to it by the path recorded on the author's machine (`Disk:Folder:DATA:SONS:x.aif` matches `DATA/SONS/x.aif`, ignoring case and CD-ROM name rules, never searching above the project) and exported under `linked/`: AIFF as WAV, QuickTime/AVI video as H.264 MP4 through a sandboxed ffmpeg, images copied, with `linked/map.json`. A Toast burn project is recognised and explained.
- **Older formats**: a raw CD image (`.bin`, 2352-byte sectors, mode 1 or mode 2) or its `.cue` sheet is converted to an ISO image in a temporary folder and mounted like any disc; a CUE sheet's `.bin` is read only from the sheet's own folder, and its first data track is used (audio tracks are ignored). A Disk Copy 4.2 floppy image (`.image`, `.dsk`) is unwrapped and mounted as a raw disk. 400K MFS disks (1984-1986) cannot be mounted by current macOS and are explained instead; HFS ("Mac OS Standard") floppies have not been tested and may not mount, since macOS 10.15 dropped HFS. Archives (StuffIt `.sit`/`.sea`, BinHex `.hqx`, Compact Pro `.cpt`, zip) are expanded into a temporary folder and exported as a project; this uses The Unarchiver's command line tool, bundled with the app (the CLI also finds Homebrew's, or `REVIVAL_UNAR`). unar runs sandboxed like ffmpeg, keeps data forks only, expands archives inside the archive one level deep, and its output is copied out with safe names within a size and file limit. Temporary images, folders and mounts are removed after the export, also when it fails.
- **Controls**: from the restored Lingo, each movie gets `controls.json` and a Controls page in the viewer listing what a visitor can do: mouse handlers (mouseUp, mouseDown, rollover and so on, with what they do: go to a movie or marker, play a sound, control the video, change the cursor), keys a keyboard handler reacts to (including keys built into names, as in Le Papillon's `castLib("inters" & the key)`: D, E, F, I, S), handlers that read the pointer, and timeouts. The app shows the controls under each movie in plain, grouped sentences.
- **Compatibility report**: each movie also gets `compat.json`: the asset Xtras its members use (QuickTime, Flash, Shockwave 3D, ...), the scripting Xtras its Lingo creates (FileIO, XML Parser, Multiuser, ...) and linked files that were not found, each marked supported, partly supported, not supported or unknown for this player, shown in the app and on the viewer's Controls page.
- **Play** runs the movie in a player window with dirplayer-rs (GPL-3.0), with Fit, Fill, 1:1 and Restart. A Lingo error that stops the movie is shown in the window and logged to `~/Library/Logs/local.directorrevival.app/player.log`.
- **Export Static Site** writes `<export>/site/`: a page per export that plays its movies in any browser (for a project, "Play the whole work" starts from its start movie with the playable layout: movies side by side, linked video and sound, links.json, exactly the files links.json lists), with Fit, Fill, 1:1, Full Screen and Restart in a toolbar that appears near the top edge, and dirplayer's licence and source notice. The site's scale modes use a small dirplayer patch (`patches/dirplayer/0001-page-scale-mode.patch`) so clicks stay mapped; checked in Chromium, WebKit and Firefox. Browsers will not play it from disk (`file://`): "Preview Site" serves it from the app on 127.0.0.1 (a random port, GET only, files inside `site/` only, until the app quits) and opens it in the default browser. To publish it, upload the folder to any web host. Publishing it distributes dirplayer under GPL-3.0 and the movies themselves.

Build a signed and notarized DMG with `scripts/build_app.sh`. It needs:
- `app-signing.env`: copy `app-signing.env.example` and set `chmod 600`. It names the Developer ID Application identity and the notarytool Keychain profile.
- tauri-cli installed project-locally: `cargo install tauri-cli --version 2.12.5 --locked --root vendor/tools`.

The manual checks are in `tests/manual/desktop-app.md`.

### Viewer

`export` also writes `index.html` (with `viewer.css`, `viewer.js`, `data.js`) into the output folder. Double-click it: it works offline from `file://`, with no server. It offers a member grid with cast/type filters and search, a detail panel (image, sound, text and reference point), the Lingo source, and an About page. Deep links select a view: `index.html#lib=homme&num=5`, `#tab=lingo&script=3`, `#movie=2` (projectors with several movies), `#q=name`. Checked in Chromium and Firefox; see `tests/manual/viewer.md`.

### ProjectorRays

ProjectorRays is built from source at a pinned commit: `scripts/build_projectorrays.sh` (needs `brew install boost`, and the mpg123 built by `scripts/build_media_tools.sh`) writes `vendor/projectorrays/bin/projectorrays`, with mpg123 linked statically, so it depends only on system libraries. `revival` finds it next to itself, in an app bundle's `Resources`, or in the development `vendor/` path, and never by searching `PATH` or parent folders. `REVIVAL_PROJECTORRAYS` overrides the location. It must not be writable by others.

ProjectorRays parses the same untrusted files, so it runs under macOS `sandbox-exec` with a deny-by-default profile:
- it may execute only itself;
- it may read only system libraries and a private work directory holding a copy of the input;
- it may write only that work directory;
- it has no network access and cannot query the machine's name;
- it has a timeout and an output cap.

Its output is copied out under the same naming rules as everything else.

### ffmpeg and unar

`scripts/build_media_tools.sh` builds ffmpeg (with x264), unar and mpg123 from pinned, checksummed sources into `vendor/media-tools/`. `scripts/check_portable.sh` fails a build whose binaries link anything but system libraries or need a macOS newer than 13. The sources are kept in `vendor/media-tools/sources/` and published with each binary release (see `NOTICE`).

| Path | Purpose |
|---|---|
| `crates/revival-core` | Library: container unpacking, chunk and member decoding, export |
| `crates/revival-cli` | `revival` command-line tool |
| `crates/revival-app` | Desktop app (Tauri) |

## Status

Working: the `revival` CLI and a signed, notarized macOS app (arm64): export, library, playback with dirplayer-rs, and static-site export. Known gaps are listed in `NOTICE` and in the manual protocols under `tests/manual/`.

## Development sample

The tool was developed against one real work: *Vigilance 1.0*, a Macromedia Director 8 projector built on Mac OS 9 for PowerPC. Only its data fork survived, so it no longer runs on any current Mac. The sample is not part of this repository; tests that need it are skipped unless it is present (`REVIVAL_REQUIRE_SAMPLES=1` makes its absence a failure).

From it the tool recovers:
- the embedded Director movie, re-wrapped so other tools can read it (the movie's `mmap` uses absolute offsets inside the projector, so the file is kept whole and only the first 32 bytes are replaced with a RIFX header);
- 38 Lingo scripts through ProjectorRays, and an editable, unprotected `.dir`;
- 3,682 cast members from nine embedded cast libraries: bitmaps as PNG (with the movie's custom 256-colour palette), text as UTF-8, sounds as WAV, and the palette as an Adobe Color Table;
- a playable copy that runs in the app and in an exported static site.

Notes from that recovery:
- 32-bit bitmaps are exported as RGB only: their alpha planes are inconsistent, and Director 8 does not use alpha (alpha support starts in 8.5).
- Film loops, shapes and buttons have no media of their own; their bitmaps are exported.
- The embedded PFR font ("UniversalEight") is drawn through dirplayer's outline mode, because its default glyph path garbles it.
- `experiments/vigilance-extract/` holds the first, manual export scripts.

## License

Director Revival is licensed under the GNU General Public License version 3 (`LICENSE`). Its player is dirplayer-rs, also GPL-3.0, with one small change in `patches/dirplayer/`. Third-party components and their licences are listed in `NOTICE`.
