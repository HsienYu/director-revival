#!/bin/bash
# Build the dirplayer-rs browser player (GPL-3.0,
# https://github.com/igorlira/dirplayer-rs) at a pinned commit into the
# gitignored crates/revival-app/ui/vendor/dirplayer-polyfill.js, with the
# patches in patches/dirplayer/ applied.
#
# Supply-chain care: npm packages come from the project's lockfile with
# install scripts disabled; wasm-bindgen-cli is built from source at the exact
# version the VM needs; wasm-pack runs with --no-opt and --mode no-install so it
# downloads no prebuilt binaries. Needs Node/npm, Rust with the
# wasm32-unknown-unknown target.
set -euo pipefail
REPO=https://github.com/igorlira/dirplayer-rs.git
COMMIT=68376fbb4494a6bbad4c70081ecdcb99814a74c9
WASM_PACK=0.15.1
WASM_BINDGEN=0.2.108
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SRC="$ROOT/vendor/dirplayer/src"
TOOLS="$ROOT/vendor/tools"
OUT="$ROOT/crates/revival-app/ui/vendor"

rustup target list --installed | grep -qx wasm32-unknown-unknown \
  || { echo "missing Rust target: rustup target add wasm32-unknown-unknown" >&2; exit 1; }
[ -x "$TOOLS/bin/wasm-pack" ] && "$TOOLS/bin/wasm-pack" --version | grep -q " $WASM_PACK" \
  || cargo install wasm-pack --version "$WASM_PACK" --locked --root "$TOOLS"
[ -x "$TOOLS/bin/wasm-bindgen" ] && "$TOOLS/bin/wasm-bindgen" --version | grep -q " $WASM_BINDGEN" \
  || cargo install wasm-bindgen-cli --version "$WASM_BINDGEN" --locked --root "$TOOLS"

rm -rf "$SRC"
mkdir -p "$SRC"
git -C "$SRC" init -q
git -C "$SRC" remote add origin "$REPO"
git -C "$SRC" fetch -q --depth 1 origin "$COMMIT"
git -C "$SRC" checkout -q FETCH_HEAD
# Director Revival's own patches (scale modes for the player window)
for patch in "$ROOT"/patches/dirplayer/*.patch; do
  [ -e "$patch" ] || continue
  git -C "$SRC" apply --check "$patch" && git -C "$SRC" apply "$patch"
done
(cd "$SRC" && npm ci --ignore-scripts --no-audit --no-fund >/dev/null)
(cd "$SRC/vm-rust" && PATH="$TOOLS/bin:$PATH" wasm-pack build --target web --no-opt --mode no-install >/dev/null)
(cd "$SRC" && npm run build-polyfill >/dev/null)

mkdir -p "$OUT"
cp "$SRC/dist-polyfill/dirplayer-polyfill.js" "$OUT/dirplayer-polyfill.js"
cp "$SRC/LICENSE" "$OUT/LICENSE-dirplayer"
echo "built $OUT/dirplayer-polyfill.js (dirplayer-rs $COMMIT, $(du -h "$OUT/dirplayer-polyfill.js" | cut -f1))"
