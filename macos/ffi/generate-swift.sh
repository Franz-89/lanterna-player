#!/usr/bin/env bash
# Builds lanterna-ffi for the host and generates the Swift bindings where the SwiftPM package expects them:
# header + module.modulemap into macos/Sources/LanternaFFI/, lanterna_ffi.swift into macos/Sources/LanternaCore/.
# Usage: generate-swift.sh [--debug|--release]   (default: --release)
set -euo pipefail
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

profile=release
case "${1:-}" in
  --debug) profile=debug ;;
  --release|"") ;;
  *) echo "usage: $0 [--debug|--release]" >&2; exit 2 ;;
esac

here="$(cd "$(dirname "$0")" && pwd)"
ffi_out="$here/../Sources/LanternaFFI"
core_out="$here/../Sources/LanternaCore"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$here"

flags=(--target aarch64-apple-darwin)
[ "$profile" = release ] && flags+=(--release)
cargo build "${flags[@]}"
cargo build "${flags[@]}" --features bindgen --bin uniffi-bindgen

target="$here/target/aarch64-apple-darwin/$profile"
mkdir -p "$ffi_out" "$core_out"
"$target/uniffi-bindgen" generate --library "$target/liblanterna_ffi.dylib" --language swift --no-format --out-dir "$work"

# SwiftPM expects the modulemap to be called module.modulemap.
mv "$work/lanterna_ffiFFI.modulemap" "$work/module.modulemap"
cp "$work/lanterna_ffiFFI.h" "$work/module.modulemap" "$ffi_out/"
cp "$work/lanterna_ffi.swift" "$core_out/"

echo "Generated Swift bindings in: $ffi_out and $core_out"
# The Swift package links this copy: always the library the bindings above were generated from.
mkdir -p "$here/target/lanterna"
cp "$target/liblanterna_ffi.a" "$here/target/lanterna/liblanterna_ffi.a"
echo "Static library ($profile): $here/target/lanterna/liblanterna_ffi.a"
