#!/usr/bin/env bash
# Builds lanterna-ffi for the host and generates the Swift bindings into macos/Generated/.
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
out="$here/../Generated"
cd "$here"

flags=(--target aarch64-apple-darwin)
[ "$profile" = release ] && flags+=(--release)
cargo build "${flags[@]}"
cargo build "${flags[@]}" --features bindgen --bin uniffi-bindgen

target="$here/target/aarch64-apple-darwin/$profile"
mkdir -p "$out"
"$target/uniffi-bindgen" generate --library "$target/liblanterna_ffi.dylib" --language swift --no-format --out-dir "$out"

# SwiftPM and Xcode expect the modulemap to be called module.modulemap.
if [ -f "$out/lanterna_ffiFFI.modulemap" ]; then
  mv "$out/lanterna_ffiFFI.modulemap" "$out/module.modulemap"
fi

echo "Generated Swift bindings in: $out"
echo "Static library: $target/liblanterna_ffi.a"
