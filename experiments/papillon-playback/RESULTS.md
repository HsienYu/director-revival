# Spike: playing Le Papillon in dirplayer

Started 2026-12-03 20:49 CET. Time box: about 2 hours of work.

User report that started it: Play stops with "Cannot set castMember prop directToStage for member of type Unknown": the QuickTime member is unknown to dirplayer.

Setup: the CLI's project export of `samples/Multilingue` (movies under their own names plus `linked/`), served over HTTP, driven by Playwright; video checked in WebKit (Chromium in Playwright has no H.264).

## Questions

| # | Question | Result | Effort to make it work |
|---|---|---|---|
| a | Which URLs does dirplayer request for linked files and sibling movies? | None for linked files: playing Papillon.dir fetched only the movie, nothing under DATA/. A page-side URL rewrite cannot help; the VM must learn to load them. | About 1 day (Rust): read each linked member's recorded path, map it to a URL next to the movie (by its tail, as `linked::resolve` does), fetch through the existing net manager |
| b | Does `go(1, "Papillon")` load the sibling movie? | Yes, when the movies are siblings: Menu -> `go(1, "Titre")` fetched /Titre.dir, whose frame script then fetched /Papillon.dir | About half a day to a day (ours): export a playable layout (movies side by side under their own names, linked media at their original relative paths, videos as MP4) and serve it through revival:// (a wider trust boundary, needing the M5-style adversarial tests) |
| c | Do linked sound members play (`sound(1).queue(member)`)? | No: a sound member without sound data becomes an empty SoundMember ("No sound chunk found"); it plays silence | About 1 day on top of (a): decode the fetched AIFF with dirplayer's own `load_aiff` into the member, and make play/queue wait for it |
| d | Can a QuickTime member be drawn from a `<video>` with movieRate 0/1/-1, movieTime, duration? | Not today: non-transition Xtra members become `Unknown`, hence the user's "Cannot set castMember prop directToStage for member of type Unknown". Feasible by following the Flash (Ruffle) design: JS writes each frame of an off-screen player into a per-sprite frame buffer (`flash_frame_buffers`) that the renderer draws like a bitmap | 3 to 5 days, the riskiest part: a new member type with duration, directToStage, loop and the sprite props movieRate/movieTime; a JS video manager; reverse play through ffmpeg-made reversed copies (13 of Papillon's video settings use `palindrome=1`, so reverse is required, not optional) |

## Log

- 2026-12-03 20:54 CET: dirplayer rebuilt (vendor/dirplayer, 1.5 GB). Served the original layout (the three .dir files side by side, `DATA` as a symlink to the sample) over HTTP and logged requests with Playwright (`scratchpad/spikerun/net.cjs`).
- Papillon.dir alone: the user's error reproduced; requests: only /Papillon.dir.
- Menu.dir then `go(1, "Titre")`: /Titre.dir, then /Papillon.dir (Titre's frame script), then the same error.
- Source reading at the pinned commit: `CastMemberType` has no video type; `MemberType::Sound` without a sound chunk becomes an empty member; Flash frames reach the renderer through `player.flash_frame_buffers`.
- `fiches` text: 13 settings use `palindrome=1` (loop forward, then back).

## Verdict

Go, with a cost: about 1 to 1.5 weeks of focused work in total, mostly inside dirplayer (Rust and TypeScript), kept as patches against the pinned commit, which have to be rebased whenever dirplayer is updated. Order of value: (b) movie switching and (a)+(c) linked sounds first, which make Menu, Titre and the soundtrack work; then (d) video, the core of Le Papillon and the riskiest part (timing of movieTime against the Lingo loop points, and smooth reverse playback).

Constraints for whatever is promoted:
- revival:// now serves only the single movie file. A playable layout with linked media widens that boundary and needs the same adversarial tests as M5.
- site.rs does not copy `linked/` yet, so a published site of Le Papillon has no media.
- Contributing the changes upstream to dirplayer-rs would avoid rebasing; that is a public post, so ask the user first.
