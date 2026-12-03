#!/bin/bash
# Build, sign, notarize and staple the Director Revival app (macOS, arm64).
#
# Needs: app-signing.env (see app-signing.env.example), the Developer ID
# Application identity in the login Keychain, the notarytool Keychain
# profile it names, and vendor/tools/bin/cargo-tauri (see README).
# Output: target/release/bundle/macos/Director Revival.app and the .dmg.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

ENV_FILE="$ROOT/app-signing.env"
[ -f "$ENV_FILE" ] || { echo "missing $ENV_FILE (copy app-signing.env.example)" >&2; exit 1; }
if [ "$(stat -f %Lp "$ENV_FILE")" != "600" ]; then echo "$ENV_FILE must be mode 600" >&2; exit 1; fi
# shellcheck disable=SC1090
source "$ENV_FILE"
[ -n "${APPLE_SIGNING_IDENTITY:-}" ] || { echo "APPLE_SIGNING_IDENTITY is empty" >&2; exit 1; }
[ -n "${NOTARY_PROFILE:-}" ] || { echo "NOTARY_PROFILE is empty (see app-signing.env.example)" >&2; exit 1; }
security find-identity -v -p codesigning | grep -qF "\"$APPLE_SIGNING_IDENTITY\"" \
  || { echo "signing identity not found in the Keychain" >&2; exit 1; }

# 1. the ProjectorRays sidecar (static, system libraries only)
[ -x vendor/projectorrays/bin/projectorrays ] || scripts/build_projectorrays.sh
mkdir -p crates/revival-app/binaries
cp vendor/projectorrays/bin/projectorrays crates/revival-app/binaries/projectorrays-aarch64-apple-darwin

# 1b. the dirplayer-rs player for "Play" (GPL-3.0; built from source, pinned)
[ -f crates/revival-app/ui/vendor/dirplayer-polyfill.js ] || scripts/build_dirplayer.sh

# 2. build and sign (Tauri signs the app and the sidecar with the hardened runtime)
(cd crates/revival-app && APPLE_SIGNING_IDENTITY="$APPLE_SIGNING_IDENTITY" \
  ../../vendor/tools/bin/cargo-tauri build --bundles app,dmg)
APP="target/release/bundle/macos/Director Revival.app"
DMG=$(ls -t target/release/bundle/dmg/*.dmg | head -1)

# 3. verify signatures before submitting
codesign --verify --deep --strict --verbose=2 "$APP"
for bin in "$APP/Contents/MacOS/revival-app" "$APP/Contents/MacOS/projectorrays"; do
  # capture first: `grep -q` closing the pipe early would fail the pipeline under pipefail
  info=$(codesign -dv --verbose=2 "$bin" 2>&1)
  [[ "$info" == *"(runtime)"* ]] || { echo "no hardened runtime on $bin" >&2; exit 1; }
done
codesign --sign "$APPLE_SIGNING_IDENTITY" --timestamp --force "$DMG"

# 4. notarize, staple, assess
xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
xcrun stapler staple "$DMG"
xcrun stapler staple "$APP"
spctl --assess --type exec --verbose=2 "$APP"
spctl --assess --type open --context context:primary-signature --verbose=2 "$DMG"
echo "signed, notarized and stapled: $APP and $DMG"
