# Manual protocol: the static viewer

The viewer's logic is covered by `crates/revival-core/tests/viewer.rs`: escaping, the content of data.js, and banned APIs. This protocol covers what only a browser can show.

## Setup

```
cargo build --release -p revival-cli
target/release/revival export "<sample>" -o <out>
```

Then open `<out>/index.html` by double-clicking it (`file://`, no server).

## Checks

| # | Action | Expected |
|---|---|---|
| 1 | Open `index.html` | Title from the input name; member grid with thumbnails; cast library and type filters with counts; "N of N members" |
| 2 | Click a bitmap, or open `#lib=decors&num=2` | Detail panel with a large preview, cast, type, status, size, depth and registration point, and an "Open exported file" link |
| 3 | Lingo tab, or `#tab=lingo&script=24` | Script list on the left and the full source on the right, in one column across the page |
| 4 | About tab | Counts by status, Lingo count, library names and a link to manifest.csv |
| 5 | Projector with several movies (`projector_d40_16bit.exe`), `#movie=5` | Movie selector with 17 entries; the 6th selected (912 members) |
| 6 | Page built by `cargo run -p revival-core --example hostile_viewer -- <dir>` | Names, notes, title and Lingo containing `<script>` and `onerror` payloads are shown as text; nothing runs, and the document title stays the literal text |

## Evidence, 2026-12-02 (Claude Code, unattended)

The Chrome extension was not connected and Google Chrome is not installed, so the checks used headless browsers over `file://`. Screenshots were inspected; DOM dumps were grepped.

- **Chromium:** Playwright's `chrome-headless-shell` 1247.
  - Check 1: 300 cards rendered, "3682 of 3682 members", no CSP or console errors.
  - Checks 2 and 3: screenshots.
  - Check 3 first exposed a layout bug: the code pane was squeezed into the 220px filter column. Fixed in `22410eb`.
  - Check 5: 17 `<option>`s, `#movie=5` selected the 6th movie, 912 members.
  - Check 6: no `<img src="x">` or `<b>` element in the DOM in any of the three views; payloads present as `&lt;...` text; title unchanged.
- **Firefox Developer Edition**, headless `--screenshot`:
  - Checks 1-3 pass, in the dark theme.
  - The first run showed empty thumbnails. With the CSP removed they were still empty; with lazy loading removed they appeared. Lazy loading was therefore dropped (`loading="lazy"`); a page shows at most 300 small thumbnails.
  - Check 6 was not run in Firefox, because headless Firefox does not dump the DOM.
- **Safari: not verified.** It cannot be automated without enabling Remote Automation, a settings change left to the user.

## For the user

Open an exported `index.html` in Safari once and run checks 1-3.
