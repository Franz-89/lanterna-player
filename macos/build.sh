#!/usr/bin/env bash
# Builds Lanterna.app: the Rust FFI library, the generated Swift bindings, the Swift package and the app bundle.
# Usage: build.sh [debug|release] [--bundle|--no-bundle]   (default: release)
#        build.sh --check   runs the tests of the string-table and theme generators (tools/test_gen_strings.py,
#                           tools/test_gen_theme.py), checks that shared/theme/theme.toml generates, and stops
# A release build is universal (arm64 + x86_64): the Rust library, the Swift executable and the bundled libmpv. It builds
# libmpv and its libraries from source the first time (tools/build-deps.sh, cached in ~/Library/Caches/lanterna-deps, about
# 4 minutes once, then a second) and copies them into Contents/Frameworks (tools/bundle-libmpv.py), so the app runs without
# Homebrew. A debug build is for this Mac's architecture only and skips the copy (the app then loads the Homebrew libmpv);
# `--bundle` forces it (the universal libmpv when it has been built, else Homebrew's), `--no-bundle` skips it.
set -euo pipefail

if [ "${1:-}" = "--check" ]; then
  here="$(cd "$(dirname "$0")" && pwd)"
  python3 "$here/tools/test_gen_strings.py"
  python3 "$here/tools/test_gen_theme.py"
  # The shared theme values must generate cleanly: gen-theme.py fails on a bad section, key or type.
  python3 "$here/tools/gen-theme.py" --out "$(mktemp -d)/ThemeValues.swift"
  exit 0
fi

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

# The interface texts: shared/i18n + macos/i18n become static Swift tables. Fails the build when a language
# misses a key or a placeholder differs from Italian.
python3 tools/gen-strings.py

# The interface values shared with Windows and Linux (shared/theme/theme.toml) become Swift constants.
python3 tools/gen-theme.py

deps_lib="${LANTERNA_DEPS_DIR:-$HOME/Library/Caches/lanterna-deps}/universal/lib"
if [ "$profile" = release ]; then
  arch_flags=(--arch arm64 --arch x86_64)
  bash ffi/generate-swift.sh --release --universal
  [ "$bundle" = yes ] && bash tools/build-deps.sh
else
  arch_flags=()
  bash ffi/generate-swift.sh --debug
fi
swift build -c "$profile" ${arch_flags[@]+"${arch_flags[@]}"}

bin_dir="$(swift build -c "$profile" ${arch_flags[@]+"${arch_flags[@]}"} --show-bin-path)"
app="$here/build/Lanterna.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$bin_dir/Lanterna" "$app/Contents/MacOS/Lanterna"
cp "$here/Info.plist" "$app/Contents/Info.plist"
mkdir -p "$app/Contents/Resources"
cp "$here/Assets/Lanterna.icns" "$app/Contents/Resources/Lanterna.icns"
if [ "$bundle" = yes ]; then
  if [ -f "$deps_lib/libmpv.2.dylib" ]; then
    source=(--source "$deps_lib/libmpv.2.dylib")
    # The ffmpeg command-line tool (converts files for a TV) comes from the same build.
    [ -f "$deps_lib/../bin/ffmpeg" ] && source+=(--ffmpeg "$deps_lib/../bin/ffmpeg")
    # The licences of the bundled libraries (LGPL and permissive) travel with them.
    cp -R "$deps_lib/../licenses" "$app/Contents/Resources/Licenses"
    # The notices file the About panel offers: the component lines of the README (name, version, licence, source).
    if [ -f "$app/Contents/Resources/Licenses/README.txt" ]; then
      {
        cat <<'NOTICES'
Lanterna - third-party notices
==============================

Lanterna plays video through libmpv. libmpv and the libraries below are bundled as separate dynamic
libraries (Contents/Frameworks), built from unmodified source releases. libmpv, FFmpeg, libplacebo and FriBidi are
under the GNU Lesser General Public License, version 2.1 or (at your option) any later version; you may replace
them with your own builds. The full licence texts and the build notes are in the Licenses folder next to this file.

Components (name, version, licence, source)
-------------------------------------------
NOTICES
        grep -E 'https?://' "$app/Contents/Resources/Licenses/README.txt"
      } > "$app/Contents/Resources/Licenses/THIRD-PARTY-NOTICES.txt"
    fi
  else
    echo "warning: no universal libmpv in $deps_lib, bundling Homebrew's (arm64 only, GPL): for local use only" >&2
    source=()
  fi
  # Also signs every dylib and the app.
  python3 "$here/tools/bundle-libmpv.py" "$app" ${source[@]+"${source[@]}"}
else
  codesign --force --sign - "$app"
fi

echo "Built: $app"
