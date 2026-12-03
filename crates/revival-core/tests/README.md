# revival-core integration tests

Run: `cargo test -p revival-core` from the repo root (`cargo test --workspace` runs everything). Before marking work done, run with `REVIVAL_REQUIRE_SAMPLES=1`, which turns every missing sample, fixture, corpus or ProjectorRays build into a failure instead of a `SKIP:` line.

Layout: Rust convention puts integration tests in `crates/<crate>/tests/`, next to the crate, not in a top-level `tests/`. This is a deliberate deviation from the global rule (Section 5, "Test File Organization"), where ecosystem convention wins. Manual protocols are in `tests/manual/` at the repo root.

| File | Covers |
|---|---|
| `container.rs` | Container detection and extraction: Vigilance golden values, all 29 fixtures (D4-D12, Mac and Windows), all 312 corpus files, one movie per standalone file, and adversarial input (truncation, lying lengths and pointers, bad MacBinary CRC, `.app` symlink escapes of the executable, `Contents` and `MacOS`) |
| `riff.rs` | imap/mmap/KEY*/CAS* reader: Vigilance counts match ProjectorRays; consistency of every uncompressed corpus and fixture movie; adversarial tables and pointers |
| `bitmap.rs` | Member table and bitmap decoding (1-32 bit, compressed and raw), compared pixel by pixel with tonguetwister's source BMPs and Director's own conversions; all Vigilance bitmaps; linked-file paths; adversarial sizes and data |
| `palette.rs` | Built-in palettes against Director's own 8/4/2-bit to 32-bit conversions; the System Mac table against its formula |
| `media.rs` | Cast library names and order (MCsL), STXT text and encodings (Mac Roman, cp1252, Big5), Lingo UTF-8 transcoding, sndH/sndS to WAV (overflow-safe header), ediM sniffing, D4 member labelling, invisible-character filtering |
| `d4.rs` | Director 4: version from the config chunk (D4/D5/D8), the D4 CASt layout (kinds, names, data), the D4 bitmap header (no palette cast field), all 85 D4 bitmaps in the corpora and fixtures decoding at their declared size, D4 palettes, truncated D4 headers. No D4 image has an independent pixel reference, so pixels were checked visually (contact sheet, 2026-12-02) |
| `export.rs` | Export of every member plus `manifest.csv`; cross-check with the Python prototype (3468 PNG pixel-identical, texts and WAVs byte-identical); no overwrite; linked/empty bitmaps; D4 members; CSV escaping and formula defusing |
| `decompiler.rs` | ProjectorRays as an untrusted subprocess. Fake decompilers (shell scripts, run with `allow_shell_for_tests`) that write or read outside the sandbox, leave symlinks, use hostile names, hang, crash, print terminal escapes or exceed the output limit; trust checks on the binary and its directories; the production profile refusing a shell; and the real ProjectorRays under the production profile (Vigilance Lingo, a compressed D12 movie) |
| `viewer.rs` | `data.js` JSON escaping (no `<`, `>`, `&`, all non-ASCII as `\u`), hostile names, notes and Lingo, no overwrite, Vigilance content counts, and a ban on HTML/code-parsing APIs in `viewer.js` |
| `disc.rs` | Disc images and look-alikes recognised by content; hybrid images mounted read-only and detached on drop; failed mounts and option-like names |
| `legacy.rs` | Raw CD images to ISO (mode 1, mode 2, no sync, partial sectors; truncated, wrong-mode, contradictory and 6 GB sparse images refused), CUE sheets (parsing, malformed sheets, the `.bin` only from the sheet's folder: `..`, absolute paths, subfolders and outward symlinks refused; audio tracks skipped), Disk Copy 4.2 (header checks against the file, lying sizes, MFS explained), and real images made with hdiutil mounted, listed and cleaned up (no mount, no temporary image left) |
| `archive.rs` | Archives through a sandboxed unar: detection by content, the missing-tool message, trust checks, the Le Papillon StuffIt 5 sample (data fork only, exported as a project, folder removed on drop), a hostile zip (`../` and absolute names, a symlink, control and bidi characters, `CON`, AppleDouble sidecars, `__MACOSX`: nothing outside, safe names), nesting one level only, byte and file budgets, corrupt input |
| `paths.rs` | `safe_file_stem`: separators, traversal, Windows-forbidden characters and device names, control/format characters, length bound |
| `samples.rs` | The sample harness (path-escape refusal) and byte-level facts about the Vigilance sample |
| `common/` | `find_sample`, `require_sample`, `require_fixture`, `corpus_files`, `projectorrays`, and a minimal BMP reader (`bmp.rs`) for ground truth |

## Test data

- **Samples:** local copyrighted works in the gitignored `samples/` directory of the main checkout. Worktrees find them through git's common dir, and `REVIVAL_SAMPLES_DIR` overrides the location.
- **Fixtures:** the unpacker.py projectors (D4-D12). `scripts/fetch_fixtures.sh` fetches them into `fixtures/`.
- **Corpora:** 312 openly licensed test movies, from tonguetwister (MIT), ScummVM director-tests (GPL-2.0), BlingoEngine (MIT) and DirectorCastRipper (MIT). `scripts/fetch_corpora.sh` fetches them into `fixtures/corpora/`, each corpus with its licence and a `SOURCE.txt`.
- **ProjectorRays:** `scripts/build_projectorrays.sh` builds it into `vendor/projectorrays/bin/`.

All of these are pinned to commits, checked against SHA-256 where downloaded, and never committed.

Coverage expectation: every container and decoder path has a golden test on real data, plus adversarial cases at every trust boundary.
