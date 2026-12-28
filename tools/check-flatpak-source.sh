#!/usr/bin/env bash
# Copies the tree as the Flatpak manifest takes it, without what its `skip` list leaves out, and asks
# cargo to resolve the Linux build there. A path dependency in a skipped folder fails here, not only
# when a release builds the Flatpak.
set -euo pipefail
cd "$(dirname "$0")/.."

manifest=linux/flatpak/io.github.franz_89.lanterna-player.yml
skip=$(awk '/^ *skip:$/ { on = 1; next } on && /^ *- / { sub(/^ *- */, ""); print; next }
            on && !/^ *#/ { exit }' "$manifest")
[ -n "$skip" ] || { echo "::error file=$manifest::no skip list found" >&2; exit 1; }

copy=$(mktemp -d)
trap 'rm -rf "$copy"' EXIT

# Copies the folder `$1`, going down only where something below it is left out.
take() {
  local entry path
  mkdir -p "$copy/$1"
  for entry in "$1"/* "$1"/.[!.]*; do
    [ -e "$entry" ] || continue
    path=${entry#./}
    if grep -qxF -- "$path" <<<"$skip"; then
      continue
    elif [ -d "$entry" ] && grep -q -- "^$path/" <<<"$skip"; then
      take "$entry"
    else
      cp -R "$entry" "$copy/$path"
    fi
  done
}
take .

if ! cargo metadata --locked --format-version 1 --manifest-path "$copy/linux/Cargo.toml" >/dev/null; then
  echo "::error file=$manifest::cargo cannot read the Linux build from the source the Flatpak takes" >&2
  exit 1
fi
echo "Flatpak source: cargo resolves the Linux build"
