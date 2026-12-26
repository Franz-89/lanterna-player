#!/usr/bin/env bash
# Builds Lanterna.app: the Rust FFI library, the generated Swift bindings, the Swift package and the app bundle.
# Usage: build.sh [debug|release] [--bundle|--no-bundle]   (default: release)
#        build.sh --check   runs the tests of the string-table, theme and icon generators (tools/test_gen_strings.py,
#                           tools/test_gen_theme.py, tools/test_gen_icons.py), checks that shared/theme/theme.toml and
#                           shared/icons/material generate, and stops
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
  python3 "$here/tools/test_gen_icons.py"
  python3 -W ignore "$here/../tools/test_gen_rust_notices.py"
  # The shared theme values must generate cleanly: gen-theme.py fails on a bad section, key or type.
  python3 "$here/tools/gen-theme.py" --out "$(mktemp -d)/ThemeValues.swift"
  # The shared icons must generate cleanly: gen-icons.py fails on an unknown path command or a coordinate outside the box.
  python3 "$here/tools/gen-icons.py" --out "$(mktemp -d)/MaterialIcons.swift"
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

# The interface icons (shared/icons/material/*.svg) become Swift CGPath glyphs.
python3 tools/gen-icons.py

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
# Document icons named by CFBundleTypeIconFile / UTTypeIconFile in Info.plist.
for icon in FileVideo FileAudio FileVideo360 FileImage FileModel FileImage360; do
    cp "$here/Assets/$icon.icns" "$app/Contents/Resources/$icon.icns"
done
if [ "$bundle" = yes ]; then
  if [ -f "$deps_lib/libmpv.2.dylib" ]; then
    source=(--source "$deps_lib/libmpv.2.dylib")
    # The ffmpeg command-line tool (converts files for a TV) comes from the same build.
    [ -f "$deps_lib/../bin/ffmpeg" ] && source+=(--ffmpeg "$deps_lib/../bin/ffmpeg")
    # The licences of the bundled libraries (LGPL and permissive) travel with them.
    cp -R "$deps_lib/../licenses" "$app/Contents/Resources/Licenses"
    licenses="$app/Contents/Resources/Licenses"
    version="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$here/Info.plist")"
    # The notices file the About panel offers: the template with the component lines of the README (name,
    # version, licence, source) in it.
    python3 - "$here/THIRD-PARTY-NOTICES.template.txt" "$licenses/README.txt" "$version" \
        > "$licenses/THIRD-PARTY-NOTICES.txt" <<'PY'
import re, sys
template, readme, version = sys.argv[1:4]
components = [l.rstrip("\n") for l in open(readme, encoding="utf-8") if re.search(r"https?://", l)]
if not components:
    sys.exit("build.sh: no component lines in the licence README")
text = open(template, encoding="utf-8").read().replace("@VERSION@", version)
sys.stdout.write(text.replace("@COMPONENTS@", "\n".join(components)))
PY
    # Lanterna's own licence (GPL-3.0-or-later) and the attribution notices of the linked Rust crates.
    cp "$here/../LICENSE" "$licenses/LICENSE"
    # The interface icons are Material Symbols Rounded (Apache-2.0): the licence text travels with the app.
    cp "$here/../shared/icons/material/LICENSE" "$licenses/Material-Symbols-Apache-2.0.txt"
    python3 "$here/../tools/gen-rust-notices.py" --manifest-path "$here/ffi/Cargo.toml" \
      --target aarch64-apple-darwin --target x86_64-apple-darwin --out "$licenses/THIRD-PARTY-RUST.txt"
    # A release must not lose a notice silently.
    for f in README.txt THIRD-PARTY-NOTICES.txt THIRD-PARTY-RUST.txt LICENSE mpv-Copyright mpv-LICENSE.LGPL \
        ffmpeg-COPYING.LGPLv2.1 lame-COPYING SVT-AV1-PATENTS.md SVT-AV1-NOTICES.txt libplacebo-LICENSE fast_float-LICENSE-MIT \
        Vulkan-Headers-LICENSE.md Material-Symbols-Apache-2.0.txt; do
      [ -s "$licenses/$f" ] || { echo "build.sh: $licenses/$f is missing or empty" >&2; exit 1; }
    done
    for word in "GPL-3.0-or-later" "Hy-MT3" "llama.cpp" "FreeType Project" "Written offer" "Material Symbols"; do
      grep -q "$word" "$licenses/THIRD-PARTY-NOTICES.txt" \
        || { echo "build.sh: THIRD-PARTY-NOTICES.txt does not mention '$word'" >&2; exit 1; }
    done
    # The bundled mpv is patched: the notice must say so.
    if ls "$here"/tools/patches/*.patch >/dev/null 2>&1; then
      grep -q "patch" "$licenses/THIRD-PARTY-NOTICES.txt" \
        || { echo "build.sh: the libmpv build is patched but THIRD-PARTY-NOTICES.txt does not say so" >&2; exit 1; }
    fi
  elif [ "$profile" = release ]; then
    # Homebrew's libmpv is GPL and for one architecture: never in a release.
    echo "error: no universal libmpv in $deps_lib: run tools/build-deps.sh (a release does not fall back to Homebrew's GPL libmpv)" >&2
    exit 1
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
