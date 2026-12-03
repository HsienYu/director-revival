# Spike register

| Spike | Status | Started | Notes |
|---|---|---|---|
| `vigilance-extract/` | active | 2026-12-02 | One-off extraction of the Vigilance 1.0 (Director 8, Mac OS 9 PPC) projector: `rewrap.py`, `dirlib.py`, `export_media.py`. Big-endian D8 only. To be promoted into `src/` through TDD, not copied. |
| `version-matrix/` | discarded (findings kept in RESULTS.md) | 2026-12-02 | Run the pipeline over the 29 unpacker.py fixtures (D4-D12, Mac/Win) to measure what ProjectorRays and our decoders handle. Result set the v1 scope. |
| `dirplayer-spike/` | active | 2026-12-02 | Can dirplayer-rs (GPL-3.0) play revived works? Vigilance (D8) loads, runs its Lingo and animates in the native harness, with 2 off-browser text patches. Findings in RESULTS.md; no third-party code in the repo. |
