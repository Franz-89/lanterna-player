#!/usr/bin/env bash
# Builds Lanterna.app: the Rust FFI library, the generated Swift bindings, the Swift package and the app bundle.
# Usage: build.sh [debug|release] [--no-bundle]   (default: release)
# A release build copies libmpv and its dylibs into Contents/Frameworks (tools/bundle-libmpv.py), so the app runs without
# Homebrew. A debug build skips that (the app then loads the Homebrew libmpv); `--bundle` forces it, `--no-bundle` skips it.
set -euo pipefail

profile="${1:-release}"
bundle=""
for flag in "${@:2}"; do
  case "$flag" in
    --bundle) bundle=yes ;;
    --no-bundle) bundle=no ;;
    *) echo "usage: $0 [debug|release] [--bundle|--no-bundle]" >&2; exit 2 ;;
  esac
done
if [ -z "$bundle" ]; then
  if [ "$profile" = release ]; then bundle=yes; else bundle=no; fi
fi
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
if [ "$bundle" = yes ]; then
  # Also signs every dylib and the app.
  python3 "$here/tools/bundle-libmpv.py" "$app"
else
  codesign --force --sign - "$app"
fi

echo "Built: $app"
