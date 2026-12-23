#!/usr/bin/env bash
# Proves the generated Swift bindings compile, link and run: builds (debug) via generate-swift.sh,
# compiles a tiny Swift program against the generated header and the static library, runs it.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ffi="$here/.."
gen="$ffi/../Sources/LanternaFFI"
swiftgen="$ffi/../Sources/LanternaCore"
mpv="${LANTERNA_MPV_DLL:-/opt/homebrew/lib/libmpv.2.dylib}"
sample="$ffi/../../samples/h264-1080p.mp4"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

bash "$ffi/generate-swift.sh" --debug
lib="$ffi/target/aarch64-apple-darwin/debug"

swiftc -o "$work/smoke" \
  "$swiftgen/lanterna_ffi.swift" "$here/swift-smoke/main.swift" \
  -Xcc -fmodule-map-file="$gen/module.modulemap" -I "$gen" \
  -L "$lib" -llanterna_ffi \
  -framework CoreFoundation -framework Security -framework SystemConfiguration -lc++
"$work/smoke" "$mpv" "$sample" "$work"
