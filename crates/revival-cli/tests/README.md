# revival-cli integration tests

Run: `cargo test -p revival-cli` (use `REVIVAL_REQUIRE_SAMPLES=1` before marking work done).

`cli.rs` runs the built `revival` binary as a black box:
- **Arguments:** exit codes (0 for success, 1 for failure, 2 for usage errors); stdout and stderr; hostile arguments (non-UTF-8) give an error, not a panic; unknown encodings are refused.
- **`unpack`:** Vigilance; no overwrite; non-Director and missing inputs.
- **`export`:**
  - media, manifest and the viewer page;
  - refusal of a folder with a previous export;
  - explicit `--encoding`;
  - Lingo through the real ProjectorRays;
  - `--no-lingo`;
  - a missing ProjectorRays only warns;
  - Shockwave decompression (D12 fixture).
- **Failure paths, with a fake ProjectorRays:**
  - a Lingo failure keeps the media and sets exit code 1;
  - legacy-encoded Lingo is stored as UTF-8;
  - terminal escapes from the decompiler never reach the terminal.

  The fake is compiled from Rust with `rustc` at test time, with its behaviour chosen by `REVIVAL_FAKE_MODE`. It is not a shell script because the production sandbox runs no shell.
