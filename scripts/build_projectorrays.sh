#!/bin/bash
# Build ProjectorRays (MPL-2.0, https://github.com/ProjectorRays/ProjectorRays)
# from source at a pinned commit into the gitignored vendor/projectorrays/.
# Needs Boost's headers (brew install boost) and the mpg123 built by
# scripts/build_media_tools.sh, so the result runs on macOS 13 and later.
set -euo pipefail
REPO=https://github.com/ProjectorRays/ProjectorRays.git
COMMIT=6f9bcebf626b43719abe2affcbbcb041d154d666
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DEST="$ROOT/vendor/projectorrays"
PREFIX=$(brew --prefix 2>/dev/null || echo /usr/local)
TOOLS="$ROOT/vendor/media-tools"
export MACOSX_DEPLOYMENT_TARGET=13.0

rm -rf "$DEST/src"
mkdir -p "$DEST/src" "$DEST/bin"
git -C "$DEST/src" init -q
git -C "$DEST/src" remote add origin "$REPO"
git -C "$DEST/src" fetch -q --depth 1 origin "$COMMIT"
git -C "$DEST/src" checkout -q FETCH_HEAD
# Pass Homebrew paths through the environment so the Makefile's own
# CPPFLAGS (version defines) are not overridden. mpg123 is linked
# statically, so the binary depends only on system libraries: the sandbox
# then needs no access to Homebrew, and the binary can be bundled.
MPG123_A="$TOOLS/lib/libmpg123.a"
[ -f "$MPG123_A" ] || { echo "missing $MPG123_A (run scripts/build_media_tools.sh)" >&2; exit 1; }
CPATH="$TOOLS/include:$PREFIX/opt/boost/include" make -C "$DEST/src" -j"$(sysctl -n hw.ncpu 2>/dev/null || nproc)" release LDLIBS="-lz $MPG123_A" >/dev/null
cp "$DEST/src/projectorrays" "$DEST/bin/projectorrays"
cp "$DEST/src/LICENSE" "$DEST/bin/LICENSE-ProjectorRays"
"$ROOT/scripts/check_portable.sh" "$DEST/bin/projectorrays"
echo "built $DEST/bin/projectorrays (commit $COMMIT, system libraries only)"
