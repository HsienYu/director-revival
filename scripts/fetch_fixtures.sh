#!/bin/bash
# Fetch the Director projector test fixtures from unpacker.py (MIT licence,
# https://github.com/59de44955ebd/unpacker.py), pinned to a commit and verified
# by SHA-256. They go into the gitignored fixtures/ directory; they are
# third-party binaries and are never committed.
set -eu
REPO=https://github.com/59de44955ebd/unpacker.py.git
COMMIT=86d71a88c8ca3b6d8bcef2bb8d44d721b718ff5e
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DEST="$ROOT/fixtures/unpacker"
SUMS="$ROOT/scripts/fixtures.sha256"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
git -C "$TMP" init -q
git -C "$TMP" remote add origin "$REPO"
git -C "$TMP" fetch -q --depth 1 origin "$COMMIT"
git -C "$TMP" checkout -q FETCH_HEAD

# Verify before installing: any mismatch leaves fixtures/ untouched.
[ -s "$SUMS" ] || { echo "checksum list missing or empty: $SUMS" >&2; exit 1; }
(cd "$TMP" && shasum -a 256 -c "$SUMS" --quiet)
# The checksums cover only the files they list, so also require that the
# fetched tree holds exactly those files and no symlinks (which could point
# outside fixtures/ once copied).
if [ -n "$(cd "$TMP" && find test_files -type l)" ]; then
  echo "unexpected symlink in fetched fixtures" >&2; exit 1
fi
EXPECTED=$(sed -n 's/^[0-9a-f]\{64\}  \(test_files\/.*\)$/\1/p' "$SUMS" | LC_ALL=C sort)
ACTUAL=$(cd "$TMP" && find test_files -type f | LC_ALL=C sort)
if [ "$EXPECTED" != "$ACTUAL" ]; then
  echo "fetched fixture set differs from the checksum list" >&2
  diff <(echo "$EXPECTED") <(echo "$ACTUAL") >&2 || true
  exit 1
fi

mkdir -p "$DEST"
rm -rf "$DEST/test_files"
cp -R "$TMP/test_files" "$DEST/test_files"
cp "$TMP/LICENSE" "$DEST/LICENSE"
echo "fixtures installed in $DEST/test_files ($(find "$DEST/test_files" -type f | wc -l | tr -d ' ') files, commit $COMMIT)"
