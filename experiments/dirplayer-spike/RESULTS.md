# Spike: can dirplayer-rs play the revived works? (2026-12-02)

Question: the user expects the revived work to *run*, not only to be browsed. Can an existing open-source Director runtime play it, so that the tool can offer "Play" for any version, instead of a hand port of each work?

Candidate: dirplayer-rs (https://github.com/igorlira/dirplayer-rs, GPL-3.0), commit `68376fbb4494a6bbad4c70081ecdcb99814a74c9` (2026-09-06). It is a Shockwave/Director player in Rust, compiled to WebAssembly for browsers. It reads uncompressed (`MV93`) and compressed (`FGDM`) movies.

Method:
- Use its *native* test harness (`vm_rust::player::testing::TestPlayer`) from a small runner. The runner and the clone live in the scratchpad only; no third-party code is in this repo. This avoids its npm/Vite toolchain (about 1,950 packages).
- The user approved building and running it.
- Input: Vigilance's movie as extracted by `revival unpack` (`.dxr`, Director 8, Mac).

Patches needed off-browser (scratchpad copy only), both in `font.rs`. `web_sys::window()` panics outside wasm, so the native fallbacks were unreachable:
1. `measure_text_native_styled` returns an estimate natively.
2. `render_native_text_to_bitmap_with_caret` skips text drawing natively.

In the browser build, where the player is meant to run, both use a canvas and need no patch.

Result:
- Loads: 13,199 chunks. One warning: member #63, a font Xtra ("Ole"), is unimplemented.
- Lingo runs: `init` and then 360 frames without a script error.
- Renders the game: the isometric city of 16 blocks with pedestrians, cars and shops placed by the Lingo at run time (the stage is 800x600).
- Animates: after the switch from the first frame, 3,800 to 15,000 pixels change per 30 frames, growing as pedestrians are added. This matches `gestion_nb_passant`.
- The playhead loops on frame 2 (`go to the frame`) while the game runs. That is normal for a Director game.

Not yet checked:
- Text in the browser build.
- Sound.
- Mouse interaction (arrests by clicking).
- The other casts' animations over a long run.
- Other Director versions: D4 to D7 and D10 to D12 have not been tried.

Conclusion: dirplayer-rs is a viable general runtime. It is the generic "HTML5 runtime" the user asked about; a hand-written HTML5 port would work for one title only. Next step: build its browser player (wasm plus its JS glue) and wire a "Play" button into the viewer and the app (the Tauri app is a webview, so it can host the player).

Licence: GPL-3.0. Fine for private use, as the user decided for this tool. Distributing a build that bundles it would make that build GPL.

## Browser build (same day)

- **Build, with no install scripts and no downloaded binaries:**
  - `npm ci --ignore-scripts` (1,925 packages from the lockfile);
  - wasm-bindgen-cli 0.2.108 built from source;
  - `wasm-pack 0.15.1 build --target web --no-opt` (10 MB wasm);
  - `npm run build-polyfill`, which gives an 18 MB single-file polyfill with the wasm embedded.
  - No patches are needed for the wasm build.
- **Over `http://127.0.0.1`:** `<embed src="vigilance.dxr" type="application/x-director">` loads (13,199 chunks) and renders the city with pedestrians.
  - In headless Chromium the stage was drawn offset to the bottom right. The centring transform was computed while the canvas was still 1x1.
- **From `file://`, with the movie handed over as a blob URL:** the VM initialises, but the movie never loads (the stage stays 1x1, with no error).
- **Consequence:** the player needs an HTTP-like origin. In the app that is a custom URI scheme; the `file://` viewer cannot play by itself.
