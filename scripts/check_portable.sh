#!/bin/bash
# Fail unless every given binary can run on another Mac: arm64, system
# libraries only, built for the macOS version the app claims (13.0).
set -euo pipefail
for b in "$@"; do
  file -b "$b" | grep -q arm64 || { echo "not arm64: $b" >&2; exit 1; }
  bad=$(otool -L "$b" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/Library/)' || true)
  [ -z "$bad" ] || { echo "$b needs libraries other Macs lack:" >&2; echo "$bad" >&2; exit 1; }
  min=$(otool -l "$b" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit}')
  [ -n "$min" ] && [ "${min%%.*}" -le 13 ] || { echo "$b needs macOS ${min:-unknown}, the app claims 13.0" >&2; exit 1; }
  echo "portable: $(basename "$b") (macOS $min+, system libraries only)"
done
