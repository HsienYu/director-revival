#!/usr/bin/env bash
# Development only: rebuild the dirplayer polyfill from the existing
# vendor/dirplayer/src without fetching or re-applying patches (which
# build_dirplayer.sh does from scratch, wiping local edits). Patches in
# progress live as commits in vendor/dirplayer/src; export them with
#   git -C vendor/dirplayer/src diff <base> > patches/dirplayer/NNNN-name.patch
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SRC="$ROOT/vendor/dirplayer/src"
TOOLS="$ROOT/vendor/tools"
OUT="$ROOT/crates/revival-app/ui/vendor"
[ -d "$SRC/vm-rust" ] || { echo "no $SRC; run scripts/build_dirplayer.sh first" >&2; exit 1; }
(cd "$SRC/vm-rust" && PATH="$TOOLS/bin:$PATH" wasm-pack build --target web --no-opt --mode no-install >/dev/null)
(cd "$SRC" && npm run build-polyfill >/dev/null)
mkdir -p "$OUT"
cp "$SRC/dist-polyfill/dirplayer-polyfill.js" "$OUT/dirplayer-polyfill.js"
echo "rebuilt $OUT/dirplayer-polyfill.js from local sources ($(git -C "$SRC" log --oneline -1))"
