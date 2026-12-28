#!/usr/bin/env bash
# Checks that every manifest carries the same version as windows/Cargo.toml (the reference): the
# Rust crates, the macOS Info.plist and the newest <release> of the Linux metainfo. Prints the
# version on stdout when all agree; the errors go to stderr as GitHub annotations and the exit
# status is 1. Used by CI on every pull request and by the release workflow.
set -u
cd "$(dirname "$0")/.." || exit 2

read_version() { sed -n 's/^version *= *"\(.*\)"/\1/p' "$1" | head -n 1; }
plist_value() { sed -n "/<key>$1<\/key>/{n;s/.*<string>\(.*\)<\/string>.*/\1/p;}" macos/Info.plist | head -n 1; }

version=$(read_version windows/Cargo.toml)
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "::error file=windows/Cargo.toml,line=3::Cannot read a x.y.z version from windows/Cargo.toml (got '$version')" >&2
  exit 1
fi

bad=0
for f in core/Cargo.toml cli/Cargo.toml windows/setup/Cargo.toml windows/kit/Cargo.toml; do
  v=$(read_version "$f")
  if [ "$v" != "$version" ]; then
    echo "::error file=$f,line=3::$f is at version '$v' but windows/Cargo.toml is at $version: bump all five Cargo.toml files together" >&2
    bad=1
  fi
done
v=$(read_version linux/Cargo.toml)
if [ "$v" != "$version" ]; then
  echo "::error file=linux/Cargo.toml,line=3::linux/Cargo.toml is at version '$v' but windows/Cargo.toml is at $version: bump linux/Cargo.toml too" >&2
  bad=1
fi
meta=linux/data/io.github.franz_89.lanterna-player.metainfo.xml
m=$(grep -m1 -o '<release version="[^"]*"' "$meta" | sed 's/.*"\(.*\)"/\1/')
if [ "$m" != "$version" ]; then
  echo "::error file=$meta::The newest <release> in $meta is '$m' but windows/Cargo.toml is at $version: add a <release version=\"$version\"> entry on top" >&2
  bad=1
fi
# The macOS app is released together with the Windows one under the same version.
v=$(read_version macos/ffi/Cargo.toml)
if [ "$v" != "$version" ]; then
  echo "::error file=macos/ffi/Cargo.toml,line=3::macos/ffi/Cargo.toml is at version '$v' but windows/Cargo.toml is at $version: bump the macOS files (macos/ffi/Cargo.toml and macos/Info.plist) together with the Windows ones" >&2
  bad=1
fi
v=$(plist_value CFBundleShortVersionString)
if [ "$v" != "$version" ]; then
  echo "::error file=macos/Info.plist::CFBundleShortVersionString in macos/Info.plist is '$v' but windows/Cargo.toml is at $version: bump the macOS files (macos/ffi/Cargo.toml and macos/Info.plist) together with the Windows ones" >&2
  bad=1
fi
# CFBundleVersion is a build number today; if it becomes a x.y.z version it must follow too.
v=$(plist_value CFBundleVersion)
if [[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$v" != "$version" ]]; then
  echo "::error file=macos/Info.plist::CFBundleVersion in macos/Info.plist is '$v' but windows/Cargo.toml is at $version: bump the macOS files together with the Windows ones" >&2
  bad=1
fi
[ "$bad" = 0 ] || exit 1
echo "$version"
