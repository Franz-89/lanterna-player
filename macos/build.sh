#!/usr/bin/env bash
# Builds Lanterna.app: the Rust FFI library, the generated Swift bindings, the Swift package and the app bundle.
# Usage: build.sh [debug|release]   (default: release)
set -euo pipefail

profile="${1:-release}"
case "$profile" in
  debug|release) ;;
  *) echo "usage: $0 [debug|release]" >&2; exit 2 ;;
esac

here="$(cd "$(dirname "$0")" && pwd)"
cd "$here"

bash ffi/generate-swift.sh "--$profile"
swift build -c "$profile"

bin_dir="$(swift build -c "$profile" --show-bin-path)"
app="$here/build/Lanterna.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$bin_dir/Lanterna" "$app/Contents/MacOS/Lanterna"
cp "$here/Info.plist" "$app/Contents/Info.plist"
mkdir -p "$app/Contents/Resources"
cp "$here/Assets/Lanterna.icns" "$app/Contents/Resources/Lanterna.icns"
codesign --force --sign - "$app"

echo "Built: $app"
