#!/usr/bin/env bash
# Builds the speech recognition engine Lanterna downloads on the Mac, from pinned whisper.cpp sources:
# whisper-server (+ whisper-cli) with the Metal backend, for Apple Silicon. The translation engine
# (llama-server) is not built here: llama.cpp publishes a macOS arm64 build with Metal that the app
# downloads from the upstream release, pinned by size and SHA-256 in core/src/speech/catalog.rs.
#
# Output (in <out-dir>): whisper-runtime-macos-arm64.tar.gz (programs and libraries at the root of the
# archive), whisper-runtime-macos-arm64.tar.gz.sha256 and the unpacked folder stage/.
# Used by .github/workflows/whisper-runtime.yml (macOS job) and for local tests. Needs cmake and the
# Xcode command line tools.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <out-dir>" >&2; exit 2; }
OUT=$1
WHISPER_REPO=https://github.com/ggml-org/whisper.cpp.git
WHISPER_TAG=v1.9.6
WHISPER_SHA=96ec4d9823e9d0211944172da35f9f29134af990
MIN_MACOS=14.0  # as the app (Package.swift, Info.plist)

[ "$(uname -m)" = arm64 ] || { echo "the speech engine is built for Apple Silicon only" >&2; exit 1; }
command -v cmake >/dev/null || { echo "cmake is not installed" >&2; exit 1; }

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
SRC=$OUT/src
BUILD=$OUT/build
STAGE=$OUT/stage
ARCHIVE=$OUT/whisper-runtime-macos-arm64.tar.gz
JOBS=${SPEECH_JOBS:-$(sysctl -n hw.ncpu)}

if [ ! -d "$SRC/.git" ]; then
  rm -rf "$SRC"
  git clone --quiet --branch "$WHISPER_TAG" --depth 1 "$WHISPER_REPO" "$SRC"
fi
ACTUAL=$(git -C "$SRC" rev-parse HEAD)
[ "$ACTUAL" = "$WHISPER_SHA" ] || { echo "whisper.cpp $WHISPER_TAG is $ACTUAL, expected $WHISPER_SHA" >&2; exit 1; }

# Shared libraries next to the programs (@loader_path), Metal with its shaders embedded in the library
# (no .metallib file to ship), no use of the builder's own CPU model, no libomp.
CMAKE_ARGS=(
  -DCMAKE_BUILD_TYPE=Release
  -DCMAKE_OSX_ARCHITECTURES=arm64
  -DCMAKE_OSX_DEPLOYMENT_TARGET=$MIN_MACOS
  -DBUILD_SHARED_LIBS=ON
  -DGGML_METAL=ON
  -DGGML_METAL_EMBED_LIBRARY=ON
  -DGGML_NATIVE=OFF
  -DGGML_OPENMP=OFF
  -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON
  '-DCMAKE_INSTALL_RPATH=@loader_path'
  -DWHISPER_BUILD_SERVER=ON
  -DWHISPER_BUILD_EXAMPLES=ON
  -DWHISPER_BUILD_TESTS=OFF
  -DWHISPER_SDL2=OFF
)
cmake -S "$SRC" -B "$BUILD" "${CMAKE_ARGS[@]}"
cmake --build "$BUILD" --parallel "$JOBS"

BIN=$BUILD/bin
rm -rf "$STAGE"
mkdir -p "$STAGE"
for p in whisper-server whisper-cli; do
  [ -x "$BIN/$p" ] || { echo "missing $p in $BIN" >&2; exit 1; }
  cp -a "$BIN/$p" "$STAGE/"
done
find "$BUILD" -name '*.dylib' -not -path "$SRC/*" -exec cp -a {} "$STAGE/" \;
for f in libggml.dylib libggml-base.dylib libggml-metal.dylib libwhisper.dylib; do
  [ -e "$STAGE/$f" ] || { echo "missing $f" >&2; exit 1; }
done
cp "$SRC/LICENSE" "$STAGE/LICENSE"
cat > "$STAGE/BUILD.txt" <<BUILDINFO
whisper.cpp source: $WHISPER_REPO
tag:                $WHISPER_TAG
commit:             $WHISPER_SHA
Architecture:       arm64 (Apple Silicon), Metal backend, shaders embedded
Minimum macOS:      $MIN_MACOS
Compiler:           $(c++ --version | head -n1)
CMake flags:        ${CMAKE_ARGS[*]}
Built by:           ${GITHUB_REPOSITORY:-local build} @ ${GITHUB_SHA:-unknown}
BUILDINFO

# Nothing may depend on a library outside the system and the folder (no Homebrew path).
if bad=$(cd "$STAGE" && for f in whisper-server whisper-cli *.dylib; do otool -L "$f" | tail -n +2 | awk '{print $1}'; done | sort -u | grep -vE '^(/usr/lib/|/System/Library/|@rpath/|@loader_path/)') && [ -n "$bad" ]; then
  echo "libraries outside the system and the folder:" >&2
  echo "$bad" >&2
  exit 1
fi
# The linker signs each binary ad hoc on Apple Silicon; check, since the kernel refuses unsigned code.
for f in "$STAGE"/whisper-server "$STAGE"/*.dylib; do codesign --verify "$f" 2>/dev/null || codesign --force --sign - "$f"; done

( cd "$STAGE" && COPYFILE_DISABLE=1 tar -czf "$ARCHIVE" -- * )
( cd "$OUT" && shasum -a 256 "$(basename "$ARCHIVE")" > "$ARCHIVE.sha256" )
tar -tzf "$ARCHIVE" | grep -qx 'whisper-server' || { echo "whisper-server is not at the archive root" >&2; exit 1; }
ls -l "$ARCHIVE"
cat "$ARCHIVE.sha256"
