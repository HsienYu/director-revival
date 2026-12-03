#!/bin/bash
# Fetch openly licensed Director test corpora into the gitignored
# fixtures/corpora/ directory, pinned to commits and verified by SHA-256.
# Only explicitly licensed sources are listed; the files stay local and are
# never committed. Licences are copied next to each corpus.
#
#   scripts/fetch_corpora.sh            fetch and verify against corpora.sha256
#   scripts/fetch_corpora.sh --record   (maintainers) fetch and rewrite corpora.sha256
#
# name | repo | commit | licence | sparse paths (space separated)
set -euo pipefail
SOURCES='
tonguetwister|lham/tonguetwister|ae8cd1555782f2e551a5d4156d8d247e08e354e1|MIT|test/data LICENSE
director-tests|scummvm/director-tests|8c8057f2e7ce4bd2f19a82d1273afe52eb8472ec|GPL-2.0|D5-win saving sortingorder stringequality LICENSE
blingo|EmmanuelTheCreator/BlingoEngine|9a801c52f34522ece5d8d7d247f4f580473e16fb|MIT (TetriGrounds demo assets excluded by its licence; not fetched)|Test/TestData/Legacy LICENSE
castripper|n0samu/DirectorCastRipper|248bd4b4b3b4112ffd0d91b8ec917285d58de5ef|MIT|DirectorCastRipper.dir LICENSE
'
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DEST="$ROOT/fixtures/corpora"
SUMS="$ROOT/scripts/corpora.sha256"
RECORD=${1:-}

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/out"
echo "$SOURCES" | while IFS='|' read -r name repo commit licence paths; do
  [ -n "$name" ] || continue
  w="$TMP/src-$name"
  git init -q "$w"
  git -C "$w" remote add origin "https://github.com/$repo.git"
  git -C "$w" config core.symlinks false
  git -C "$w" sparse-checkout set --no-cone $paths
  git -C "$w" fetch -q --depth 1 --filter=blob:none origin "$commit"
  git -C "$w" checkout -q FETCH_HEAD
  mkdir -p "$TMP/out/$name"
  for p in $paths; do
    [ -e "$w/$p" ] || { echo "$name: path $p missing at $commit" >&2; exit 1; }
    mkdir -p "$TMP/out/$name/$(dirname "$p")"
    cp -R "$w/$p" "$TMP/out/$name/$p"
  done
  printf '%s\n%s @ %s\nLicence: %s\n' "https://github.com/$repo" "$repo" "$commit" "$licence" > "$TMP/out/$name/SOURCE.txt"
done
if find "$TMP/out" -iname '*tetrigrounds*' | grep -q .; then
  echo "excluded TetriGrounds assets present; aborting" >&2; exit 1
fi
if [ -n "$(find "$TMP/out" -type l)" ]; then
  echo "unexpected symlink in fetched corpora" >&2; exit 1
fi

if [ "$RECORD" = "--record" ]; then
  (cd "$TMP/out" && find . -type f | LC_ALL=C sort | sed 's#^\./##' | tr '\n' '\0' | xargs -0 shasum -a 256) > "$SUMS"
  echo "recorded $(wc -l < "$SUMS" | tr -d ' ') checksums in $SUMS"
else
  [ -s "$SUMS" ] || { echo "checksum list missing or empty: $SUMS" >&2; exit 1; }
  (cd "$TMP/out" && shasum -a 256 -c "$SUMS" --quiet)
  EXPECTED=$(sed -n 's/^[0-9a-f]\{64\}  //p' "$SUMS" | LC_ALL=C sort)
  ACTUAL=$(cd "$TMP/out" && find . -type f | sed 's#^\./##' | LC_ALL=C sort)
  [ "$EXPECTED" = "$ACTUAL" ] || { echo "fetched corpus set differs from the checksum list" >&2; diff <(echo "$EXPECTED") <(echo "$ACTUAL") >&2 || true; exit 1; }
fi
rm -rf "$DEST"
mkdir -p "$(dirname "$DEST")"
cp -R "$TMP/out" "$DEST"
echo "corpora installed in $DEST ($(find "$DEST" -type f | wc -l | tr -d ' ') files)"
