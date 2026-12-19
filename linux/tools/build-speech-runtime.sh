#!/usr/bin/env bash
# Builds the speech engines Lanterna downloads on Linux, from pinned sources:
#   whisper -> whisper-server (+ whisper-cli): subtitle generation, whisper.cpp
#   llama   -> llama-server: local subtitle translation, llama.cpp
# Output (in <out-dir>): <name>-linux-<arch>.tar.gz with the program(s) and every library at the root
# of the archive, <name>-linux-<arch>.tar.gz.sha256, and the unpacked folder stage-<kind>/.
# <name> is whisper-runtime or llama-runtime; <arch> is x86_64 or aarch64.
#
# Used by .github/workflows/whisper-runtime.yml and for local tests.
# Environment:
#   SPEECH_VULKAN   1 (default): build the Vulkan backend, fail if glslc is missing;
#                   auto: build it when glslc is found; 0: CPU only.
#   SPEECH_JOBS     parallel build jobs (default: all cores).
set -euo pipefail

usage() { echo "usage: $0 <whisper|llama> <out-dir>" >&2; exit 2; }
[ $# -eq 2 ] || usage
KIND=$1
OUT=$2

WHISPER_REPO=https://github.com/ggml-org/whisper.cpp.git
WHISPER_TAG=v1.9.6
WHISPER_SHA=96ec4d9823e9d0211944172da35f9f29134af990
LLAMA_REPO=https://github.com/ggml-org/llama.cpp.git
LLAMA_TAG=b13435
LLAMA_SHA=0c93da0d76cbbb62489684e048407cfeff73bd31

case "$KIND" in
  whisper) REPO=$WHISPER_REPO TAG=$WHISPER_TAG SHA=$WHISPER_SHA NAME=whisper-runtime
           PROGRAMS=(whisper-server whisper-cli) MARKER=whisper-server
           KIND_FLAGS=(-DWHISPER_BUILD_SERVER=ON -DWHISPER_BUILD_EXAMPLES=ON -DWHISPER_BUILD_TESTS=OFF -DWHISPER_SDL2=OFF) ;;
  llama)   REPO=$LLAMA_REPO TAG=$LLAMA_TAG SHA=$LLAMA_SHA NAME=llama-runtime
           PROGRAMS=(llama-server) MARKER=llama-server
           KIND_FLAGS=(-DLLAMA_BUILD_SERVER=ON -DLLAMA_BUILD_TOOLS=ON -DLLAMA_BUILD_COMMON=ON -DLLAMA_BUILD_EXAMPLES=OFF
                       -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_UI=OFF -DLLAMA_OPENSSL=OFF) ;;
  *) usage ;;
esac

case "$(uname -m)" in
  x86_64|amd64) ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64 ;;
  *) echo "unsupported processor: $(uname -m)" >&2; exit 1 ;;
esac

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
SRC=$OUT/src-$KIND
BUILD=$OUT/build-$KIND
STAGE=$OUT/stage-$KIND
ARCHIVE=$OUT/$NAME-linux-$ARCH.tar.gz
JOBS=${SPEECH_JOBS:-$(nproc)}
VULKAN=${SPEECH_VULKAN:-1}

# --- Vulkan -----------------------------------------------------------------------------------------
case "$VULKAN" in
  1)    command -v glslc >/dev/null || { echo "SPEECH_VULKAN=1 but glslc is not installed (use SPEECH_VULKAN=0 for a CPU-only build)" >&2; exit 1; } ;;
  auto) if command -v glslc >/dev/null; then VULKAN=1; else echo "glslc not found: building without Vulkan"; VULKAN=0; fi ;;
  0)    ;;
  *)    echo "SPEECH_VULKAN must be 1, auto or 0" >&2; exit 2 ;;
esac

# --- Source, at the pinned commit --------------------------------------------------------------------
# A source folder left by an earlier run at another tag is replaced, not reused.
if [ -d "$SRC/.git" ] && [ "$(git -C "$SRC" rev-parse HEAD 2>/dev/null || true)" != "$SHA" ]; then
  rm -rf "$SRC"
fi
if [ ! -d "$SRC/.git" ]; then
  rm -rf "$SRC"
  git clone --quiet --branch "$TAG" --depth 1 "$REPO" "$SRC"
fi
ACTUAL=$(git -C "$SRC" rev-parse HEAD)
if [ "$ACTUAL" != "$SHA" ]; then
  echo "$REPO $TAG is $ACTUAL, expected $SHA" >&2
  exit 1
fi

# --- Build -------------------------------------------------------------------------------------------
# Shared libraries and CPU/Vulkan backends as loadable modules: ggml looks for the modules next to the
# executable, and the Vulkan module (which needs libvulkan.so.1) is only loaded when it works, so the
# program still runs on machines without Vulkan and uses the CPU. GGML_NATIVE=OFF keeps the build free
# of the builder's own CPU instructions; GGML_CPU_ALL_VARIANTS builds one CPU module per instruction
# set and ggml picks the best at run time. OpenMP is off so the programs need no libgomp from the
# system. RPATH $ORIGIN lets every program and library find the
# libraries beside it, whatever the folder.
CMAKE_ARGS=(
  -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=ON
  -DGGML_BACKEND_DL=ON
  -DGGML_CPU_ALL_VARIANTS=ON
  -DGGML_NATIVE=OFF
  -DGGML_OPENMP=OFF
  -DGGML_VULKAN="$([ "$VULKAN" = 1 ] && echo ON || echo OFF)"
  -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON
  '-DCMAKE_INSTALL_RPATH=$ORIGIN'
  -DCMAKE_INSTALL_RPATH_USE_LINK_PATH=OFF
  "${KIND_FLAGS[@]}"
)
cmake -S "$SRC" -B "$BUILD" "${CMAKE_ARGS[@]}"
# Every target is built (not only the programs) so the loadable backend modules exist too.
cmake --build "$BUILD" --parallel "$JOBS"

# --- Package: one flat folder ------------------------------------------------------------------------
BIN=$BUILD/bin
rm -rf "$STAGE"
mkdir -p "$STAGE"
for p in "${PROGRAMS[@]}"; do
  [ -x "$BIN/$p" ] || { echo "missing $p in $BIN" >&2; exit 1; }
  cp -a "$BIN/$p" "$STAGE/"
done
# Libraries and backend modules (libggml-cpu-*.so, libggml-vulkan.so), symlinks kept.
find "$BIN" -maxdepth 1 \( -name '*.so' -o -name '*.so.*' \) -exec cp -a {} "$STAGE/" \;
for f in libggml-base.so libggml.so; do
  ls "$STAGE"/$f* >/dev/null 2>&1 || { echo "missing $f" >&2; exit 1; }
done
ls "$STAGE"/libggml-cpu*.so >/dev/null 2>&1 || { echo "missing the CPU backend modules" >&2; exit 1; }
if [ "$VULKAN" = 1 ]; then
  [ -e "$STAGE/libggml-vulkan.so" ] || { echo "missing libggml-vulkan.so" >&2; exit 1; }
fi
strip --strip-unneeded "$STAGE"/*.so* "${PROGRAMS[@]/#/$STAGE/}" 2>/dev/null || true
cp "$SRC/LICENSE" "$STAGE/LICENSE"
cat > "$STAGE/BUILD.txt" <<BUILDINFO
$KIND source:  $REPO
tag:           $TAG
commit:        $SHA
Architecture:  $ARCH
Vulkan:        $([ "$VULKAN" = 1 ] && echo "yes (loadable module, optional at run time)" || echo no)
Compiler:      $(c++ --version | head -n1)
glibc:         $(ldd --version | head -n1)
CMake flags:   ${CMAKE_ARGS[*]}
Built by:      ${GITHUB_REPOSITORY:-local build} @ ${GITHUB_SHA:-unknown}
BUILDINFO

# Nothing may depend on a library that is not in the folder (libvulkan.so.1 is the loader of the
# system's Vulkan driver, needed only by the optional Vulkan module).
if missing=$(cd / && for f in "$STAGE"/*; do [ -f "$f" ] && ldd "$f" 2>/dev/null || true; done | grep 'not found' | grep -v 'libvulkan\.so' | sort -u) && [ -n "$missing" ]; then
  echo "unresolved libraries:" >&2
  echo "$missing" >&2
  exit 1
fi

# --- Archive: files at the root, deterministic order --------------------------------------------------
( cd "$STAGE" && tar --sort=name --owner=0 --group=0 --numeric-owner -czf "$ARCHIVE" * )
( cd "$OUT" && sha256sum "$(basename "$ARCHIVE")" > "$ARCHIVE.sha256" )
tar -tzf "$ARCHIVE" | grep -qx "$MARKER" || { echo "$MARKER is not at the archive root" >&2; exit 1; }
ls -l "$ARCHIVE"
cat "$ARCHIVE.sha256"
