#!/bin/bash
# Build the tools the app bundles besides ProjectorRays, from pinned sources,
# into the gitignored vendor/media-tools/:
#   ffmpeg (with x264)  linked QuickTime/AVI video to H.264 MP4   GPL-2.0-or-later
#   unar                StuffIt, BinHex, Compact Pro and zip      LGPL-2.1-or-later
#   libmpg123.a         linked into ProjectorRays                 LGPL-2.1
# They link system libraries only and run on macOS 13 and later, so the app
# needs nothing from Homebrew. Needs Xcode. The sources stay in
# vendor/media-tools/sources/, to be published next to a binary release.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DEST="$ROOT/vendor/media-tools"
export MACOSX_DEPLOYMENT_TARGET=13.0
JOBS=$(sysctl -n hw.ncpu)
mkdir -p "$DEST/sources" "$DEST/bin" "$DEST/lib" "$DEST/include" "$DEST/licenses"

# build outside the repository, so no personal path ends up in a binary
WORK=$(mktemp -d /private/tmp/revival-tools.XXXXXX)
trap 'rm -rf "$WORK"' EXIT

fetch() { # file url sha256
  local f="$DEST/sources/$1"
  [ -f "$f" ] || { curl -fsSL --proto '=https' -o "$f.part" "$2" && mv "$f.part" "$f"; }
  [ "$(shasum -a 256 "$f" | cut -d' ' -f1)" = "$3" ] || { echo "checksum mismatch: $f" >&2; exit 1; }
}
fetch ffmpeg-9.1.tar.xz https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz \
  1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
fetch XADMaster-1.10.8.tar.gz https://github.com/MacPaw/XADMaster/archive/refs/tags/v1.10.8.tar.gz \
  652953d7988b3c33f4f52b61c357afd1a7c2fc170e5e6e2219f4432b0c4cd39f
fetch universal-detector-1.1.tar.gz https://github.com/MacPaw/universal-detector/archive/refs/tags/1.1.tar.gz \
  8e8532111d0163628eb828a60d67b53133afad3f710b1967e69d3b8eee28a811
fetch mpg123-1.34.1.tar.bz2 https://www.mpg123.de/download/mpg123-1.34.1.tar.bz2 \
  e96ff1978a60511fa2e23c06bcd056d81f57e2a11de7d3dcbbaca71975fcb0ad
X264_COMMIT=b35605ace3ddf7c1a5d67a2eb553f034aef41d55
if [ ! -f "$DEST/sources/x264-$X264_COMMIT.tar.gz" ]; then
  git init -q "$WORK/x264-git"
  git -C "$WORK/x264-git" fetch -q --depth 1 https://code.videolan.org/videolan/x264.git "$X264_COMMIT"
  git -C "$WORK/x264-git" archive --format=tar.gz --prefix=x264/ \
    -o "$DEST/sources/x264-$X264_COMMIT.tar.gz" "$X264_COMMIT"
fi
for a in "$DEST"/sources/*.tar.*; do tar -xf "$a" -C "$WORK"; done

echo "x264"
(cd "$WORK/x264" && ./configure --prefix="$WORK/prefix" --enable-static --enable-pic --disable-cli \
  --disable-opencl --extra-cflags="-mmacosx-version-min=13.0" && make -j"$JOBS" && make install-lib-static) \
  > "$DEST/x264.log" 2>&1 || { tail -30 "$DEST/x264.log" >&2; exit 1; }

echo "ffmpeg"
# every native decoder and demuxer, no network, no autodetected library;
# lavfi (synthetic input) is for the tests
(cd "$WORK/ffmpeg-9.1" && PKG_CONFIG_LIBDIR="$WORK/prefix/lib/pkgconfig" ./configure --prefix=/usr/local \
  --cc=clang --enable-gpl --enable-libx264 --enable-zlib --disable-autodetect --disable-network \
  --disable-shared --enable-static --disable-doc --disable-debug --disable-ffplay --disable-devices --enable-indev=lavfi \
  --extra-cflags="-mmacosx-version-min=13.0" --extra-ldflags="-mmacosx-version-min=13.0" \
  --pkg-config-flags=--static && make -j"$JOBS" ffmpeg ffprobe) \
  > "$DEST/ffmpeg.log" 2>&1 || { tail -30 "$DEST/ffmpeg.log" >&2; exit 1; }
cp "$WORK/ffmpeg-9.1/ffmpeg" "$WORK/ffmpeg-9.1/ffprobe" "$DEST/bin/"

echo "unar"
mv "$WORK/universal-detector-1.1" "$WORK/UniversalDetector"
sed -i '' 's/libstdc++\.6\.dylib/libc++.1.dylib/g' "$WORK/XADMaster-1.10.8/XADMaster.xcodeproj/project.pbxproj"
(cd "$WORK/XADMaster-1.10.8" && for t in XADMaster unar; do
  xcodebuild -target "$t" -project XADMaster.xcodeproj SYMROOT="$WORK/unar-build" -configuration Release \
    MACOSX_DEPLOYMENT_TARGET=13.0 ARCHS=arm64 ONLY_ACTIVE_ARCH=YES CODE_SIGN_IDENTITY=- || exit 1
done) > "$DEST/unar.log" 2>&1 || { grep -E "error:|FAILED" "$DEST/unar.log" | head -20 >&2; exit 1; }
cp "$WORK/unar-build/Release/unar" "$DEST/bin/"

echo "mpg123"
(cd "$WORK/mpg123-1.34.1" && ./configure --prefix="$WORK/prefix" --enable-static --disable-shared \
  --disable-components --enable-libmpg123 CFLAGS="-O2 -mmacosx-version-min=13.0" && make -j"$JOBS" && make install) \
  > "$DEST/mpg123.log" 2>&1 || { tail -30 "$DEST/mpg123.log" >&2; exit 1; }
cp "$WORK/prefix/lib/libmpg123.a" "$DEST/lib/"
cp "$WORK"/prefix/include/*123.h "$DEST/include/"

cp "$WORK/ffmpeg-9.1/COPYING.GPLv2" "$DEST/licenses/LICENSE-ffmpeg-x264-GPLv2.txt"
cp "$WORK/XADMaster-1.10.8/LICENSE" "$DEST/licenses/LICENSE-unar-LGPLv2.1.txt"
cp "$WORK/mpg123-1.34.1/COPYING" "$DEST/licenses/LICENSE-mpg123.txt"
strip -x "$DEST/bin/ffmpeg" "$DEST/bin/ffprobe" "$DEST/bin/unar"
for b in ffmpeg ffprobe unar; do
  codesign --force --sign - "$DEST/bin/$b"
  "$ROOT/scripts/check_portable.sh" "$DEST/bin/$b"
done
