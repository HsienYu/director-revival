# Manual protocol: the desktop app

The logic the app runs is tested automatically: the export pipeline (`crates/revival-core/tests/pipeline.rs`), output folders and path checks (`crates/revival-app/tests/places.rs`), and page safety and the English-only UI (`crates/revival-app/tests/ui.rs`). This protocol covers what only a person at the Mac can check.

## Build

`scripts/build_app.sh` builds, signs (Developer ID Application, hardened runtime), notarizes (the Keychain profile named in `app-signing.env`), staples and runs `spctl`. Output: `target/release/bundle/dmg/Director Revival_0.2.0_aarch64.dmg`.

## Checks

| # | Action | Expected |
|---|---|---|
| 1 | Open the DMG, drag the app to Applications, open it | No Gatekeeper warning. The window shows "Drop a Director file here" with no empty box below the encoding menu |
| 2 | Drop `samples/Vigilance 1.0.app` onto the window | Spinner "Exporting ...", then a card "Vigilance 1.0" with "3626 exported, 18 unsupported, 38 skipped, 0 failed; 38 Lingo scripts" and "Done." |
| 3 | Click "Open Viewer" | The viewer opens in the default browser with 3682 members and a Lingo tab (38) |
| 4 | Click "Show in Finder" | Finder shows `~/Documents/Director Revival/Vigilance 1.0` |
| 5 | Drop the same file again | No new folder: the card says "Already in your library" and shows the existing export |
| 6 | "Choose File..." and pick a .dir or .exe | The same flow through the file dialog |
| 7 | Drop a non-Director file (e.g. a .txt) | A "Could not export" card with a reason; the app keeps working |
| 8 | Quit and reopen | Opens normally |
| 9 | After step 8 | The library lists Vigilance 1.0 without adding it again; Play works |
| 10 | Re-export (click twice) | The spinner runs; the folder keeps its name `Vigilance 1.0`; no `(2)` and no hidden `.reexport` folder remain |
| 11 | Remove from Library (click twice), then quit and reopen | The card is gone and stays gone; its folder is in the Trash, the original work is untouched |
| 11b | On a Mac without Homebrew, drop the Multilingue folder and `Le_Papillon.sit` | Both export; Play shows the videos with voice and music |
| 12 | Export Static Site, then Preview Site | The browser opens http://127.0.0.1:<port>/; the page lists the movie; clicking it plays it with correct text |
| 12b | In the previewed site, move the pointer to the top edge; try Fit, Fill, 1:1 and Full Screen; click a pedestrian in each | The toolbar appears only near the top; the stage scales; clicks hit what is under the pointer |
| 14 | Drop the folder `samples/Multilingue` | One card "Multilingue" with Menu, Papillon and Titre; Papillon shows 69 linked media exported; Open Viewer plays a linked sound (WAV) and a video (MP4) |
| 15 | Drop `samples/Multilingue/cdrom Papillon multilingue` | "Could not export": it is a Toast burn project; use the folder instead |
| 16 | Make an image (`hdiutil makehybrid -iso -joliet -hfs -o /tmp/p.iso samples/Multilingue`) and drop it | Exported like the folder; afterwards `hdiutil info` lists no revival-mnt volume |
| 12c | Re-export Multilingue, Export Static Site, Preview Site, click "Play the whole work" | Menu starts; choosing a language reaches Papillon with video, voice and music; the menu text is readable |
| 13 | Play until a Lingo error stops the movie (if one happens) | A message at the bottom names the error; `player.log` has it |

## Evidence, 2026-12-02 (Claude Code)

- `scripts/build_app.sh` ran to the end:
  - Signature: the app, `revival-app` and the `projectorrays` sidecar are all signed with `flags=0x10000(runtime)` and a secure timestamp; `codesign --verify --deep --strict` passes.
  - Notarization: status Accepted; stapling worked for both the DMG and the app.
  - Gatekeeper: `spctl` prints "accepted, source=Notarized Developer ID" for both.
  - Log: `test-output/app-build-signed.log` (gitignored). The identity name is in that local log only.
- The signed sidecar works under the production sandbox. `REVIVAL_PROJECTORRAYS=<app>/Contents/MacOS/projectorrays revival export` on Vigilance gave 3626 exported, 38 Lingo scripts and the viewer.
- The unsigned build was launched once. The window opened with the UI, seen in a screen capture that was deleted afterwards because it also showed other windows. The static page was checked in headless Chromium, which found the empty status box (fixed: `[hidden]` now wins over `display:flex`).
- Checks 1-8 (interactive) are **not yet done**: drag and drop, dialogs and buttons need a person. Screen capture of the app window is unavailable to the agent without granting Screen Recording.
