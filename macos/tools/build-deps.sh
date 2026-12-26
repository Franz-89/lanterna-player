#!/usr/bin/env bash
# Builds libmpv and the libraries it needs from pinned source releases, for arm64 and x86_64, and merges each
# dylib into a universal one with lipo. The result is what a release Lanterna.app bundles (tools/bundle-libmpv.py).
#
# Usage: build-deps.sh [--jobs N] [--clean]
#        build-deps.sh --package-sources DIR   downloads every pinned source archive below (SHA-256 checked) into DIR
#                      with the patches, this script and a README, and stops: the corresponding source of the
#                      libraries a release app bundles (the release workflow publishes it next to the DMG).
#   Output:  $LANTERNA_DEPS_DIR/universal/lib/libmpv.2.dylib (+ its dylibs), licence texts in universal/licenses/.
#   Cache:   $LANTERNA_DEPS_DIR, default ~/Library/Caches/lanterna-deps (downloads, build tools, per-arch builds).
#   Idempotent: a package is rebuilt only when its version or build flags change (or a package it depends on was
#   rebuilt); a second run with nothing to do takes a second. --clean removes everything but the downloads.
#
# Licence: the set is LGPL-2.1-or-later as a whole. FFmpeg is configured without --enable-gpl, --enable-version3
# and --enable-nonfree, mpv with -Dgpl=false; the other libraries are LGPL or permissive (see licences below).
#
# Nothing is taken from Homebrew: the build tools that are usually installed with it (pkg-config, meson, ninja,
# nasm, and CMake for the libraries that need it) are built from source into the cache too. Only Xcode's command line
# tools, python3, curl and tar are used.
set -euo pipefail

MIN_MACOS=14.0  # LSMinimumSystemVersion in Info.plist, platforms in Package.swift
ARCHS=(arm64 x86_64)

cache="${LANTERNA_DEPS_DIR:-$HOME/Library/Caches/lanterna-deps}"
jobs="$(sysctl -n hw.ncpu)"
clean=no
package_dir=""
while [ $# -gt 0 ]; do
  case "$1" in
    --jobs) jobs="$2"; shift 2 ;;
    --clean) clean=yes; shift ;;
    --package-sources) package_dir="${2:?--package-sources needs a folder}"; shift 2 ;;
    *) echo "usage: $0 [--jobs N] [--clean] | --package-sources DIR" >&2; exit 2 ;;
  esac
done

# --- Pinned sources: name version url sha256 (official release URLs of each project) -----------------------------
# Build tools (host only).
PKGCONF=(pkgconf 3.0.11 https://distfiles.ariadne.space/pkgconf/pkgconf-3.0.11.tar.xz
  d0cd841bc8e55b9da888106c00dc256d05b7d1d8e5a46f4be4eb4c5125bd2dc4)
NASM=(nasm 3.02 https://www.nasm.us/pub/nasm/releasebuilds/3.02/nasm-3.02.tar.xz
  87336eba53b4acfe917424ab5d500d2b0054d9f5148d35c2273ccf2cfb712f0d)
NINJA=(ninja 1.13.2 https://github.com/ninja-build/ninja/archive/refs/tags/v1.13.2.tar.gz
  974d6b2f4eeefa25625d34da3cb36bdcebe7fbce40f4c16ac0835fd1c0cbae17)
MESON=(meson 1.12.1 https://github.com/mesonbuild/meson/releases/download/1.12.1/meson-1.12.1.tar.gz
  ab0a6ca09f8ef70c564c8241fb5a23957886a0b53fb58412b5e07eaf07dba743)
CMAKE=(cmake 4.5.2 https://github.com/Kitware/CMake/releases/download/v4.5.2/cmake-4.5.2.tar.gz
  643d30d1e939eaf827a9a8c4f1ec3ff67c2f6df9f8b90dc523f2c37eb545a2a7)
# Libraries, in build order.
FRIBIDI=(fribidi 1.0.18 https://github.com/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz
  1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f)
FREETYPE=(freetype 2.15.0 https://download.savannah.gnu.org/releases/freetype/freetype-2.15.0.tar.xz
  93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5)
HARFBUZZ=(harfbuzz 15.2.0 https://github.com/harfbuzz/harfbuzz/releases/download/15.2.0/harfbuzz-15.2.0.tar.xz
  e2ec49090744383cdbe7df808c1cedaafba06a97be8dc4211fe546ba585f12cb)
LIBASS=(libass 0.17.5 https://github.com/libass/libass/releases/download/0.17.5/libass-0.17.5.tar.xz
  2dca25c0e0c837ddf00b52011b3f82cac1e4ddd3ad018227806b0c2288864acc)
DAV1D=(dav1d 1.5.5 https://code.videolan.org/videolan/dav1d/-/archive/1.5.5/dav1d-1.5.5.tar.bz2
  afc5378daba30eafd11d7b4f0ec863270d7b175f38393a2e1e0ff76f3a45c8b9)
# Encoder libraries of FFmpeg: LAME (MP3, LGPL-2.0+), Ogg, Vorbis and Opus (BSD-3-Clause), SVT-AV1 (AV1,
# BSD-3-Clause-Clear with the AOM patent licence). SVT-AV1 publishes no checksum for its archive.
LAME=(lame 4.1 https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz
  9e429838b6f7d222c1c8b13aba22adf51a3dbb5e85ef835a1a9dc3d17967bb11)
OGG=(libogg 1.3.6 https://downloads.xiph.org/releases/ogg/libogg-1.3.6.tar.xz
  5c8253428e181840cd20d41f3ca16557a9cc04bad4a3d04cce84808677fa1061)
VORBIS=(libvorbis 1.3.7 https://downloads.xiph.org/releases/vorbis/libvorbis-1.3.7.tar.xz
  b33cc4934322bcbf6efcbacf49e3ca01aadbea4114ec9589d1b1e9d20f72954b)
OPUS=(opus 1.6.1 https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz
  6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1)
SVTAV1=(svt-av1 4.3.0 https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v4.3.0/SVT-AV1-v4.3.0.tar.bz2
  9223ce06e6172ad41357ed23b3b00f036e03794b86b0e20ea9ccb3f648b8955d)
FFMPEG=(ffmpeg 9.1 https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
  1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433)
LIBPLACEBO=(libplacebo 7.387.0 https://code.videolan.org/videolan/libplacebo/-/archive/v7.387.0/libplacebo-v7.387.0.tar.bz2
  14ceeeb14d1c08fcdb1a782a06129da11f842c6fddbf3a43c1c4061406ad03d2)
# libplacebo's release archive leaves its git submodules empty; these are the commits its v7.387.0 tag pins.
# glad generates the OpenGL loader (with jinja and markupsafe); fast_float is a header-only number parser; the
# Vulkan headers are needed to compile its Vulkan stubs even with Vulkan disabled (no Vulkan code is linked).
PL_GLAD=(glad 73db193f853e2ee079bf3ca8a64aa2eaf6459043
  https://github.com/Dav1dde/glad/archive/73db193f853e2ee079bf3ca8a64aa2eaf6459043.tar.gz
  33dbeae44d8315ece57e14eba4b1b4a02ac5406d1c4f49cd20048c91522a6b9a)
PL_JINJA=(jinja 15206881c006c79667fe5154fe80c01c65410679
  https://github.com/pallets/jinja/archive/15206881c006c79667fe5154fe80c01c65410679.tar.gz
  b88a20dcc2e34072fcf4159325bc6c34cd4b29a81a8b83d15d2f28ba561da296)
PL_MARKUPSAFE=(markupsafe 297fc8e356e6836a62087949245d09a28e9f1b13
  https://github.com/pallets/markupsafe/archive/297fc8e356e6836a62087949245d09a28e9f1b13.tar.gz
  da7c010c9c81a66ac73036558c1fcb6212b50482f43211cd1254035b94f82414)
PL_FAST_FLOAT=(fast_float 97b54ca9e75f5303507699d27c6b4f4efe4641a1
  https://github.com/fastfloat/fast_float/archive/97b54ca9e75f5303507699d27c6b4f4efe4641a1.tar.gz
  2b132274539286e41f37857cac22aa8441d21bd86d55de825a3342b149f66801)
PL_VULKAN_HEADERS=(Vulkan-Headers 74d8a6cb930c68ef617b202c3ff3c59d919e086b
  https://github.com/KhronosGroup/Vulkan-Headers/archive/74d8a6cb930c68ef617b202c3ff3c59d919e086b.tar.gz
  75967a8288ff16044a86d1af462b96d2e75c435937efb75f2bb4102ab0382f29)
MPV=(mpv 0.42.0 https://github.com/mpv-player/mpv/archive/refs/tags/v0.42.0.tar.gz
  bcfebbfa2b65a6d88dc97ea18117831072373e38b5785a2afb874ed4df5070dd)

# --- Environment ---------------------------------------------------------------------------------------------------
PYTHON="${PYTHON:-$(command -v python3)}"
[ -x "$PYTHON" ] || { echo "build-deps: python3 not found" >&2; exit 1; }
for tool in clang clang++ lipo install_name_tool codesign strip curl tar shasum make; do
  command -v "$tool" >/dev/null || { echo "build-deps: $tool not found (install Xcode's command line tools)" >&2; exit 1; }
done

src_dir="$cache/src"; tools="$cache/tools"; work="$cache/work"; stamps="$cache/stamps"; out="$cache/universal"
if [ "$clean" = yes ]; then
  rm -rf "$tools" "$work" "$stamps" "$out" "$cache"/prefix-*
fi
mkdir -p "$src_dir" "$tools/bin" "$work" "$stamps"

# Only the system, Xcode and our own tools: no Homebrew headers, libraries, .pc files or programs may leak in.
unset CPATH LIBRARY_PATH C_INCLUDE_PATH CPLUS_INCLUDE_PATH OBJC_INCLUDE_PATH CFLAGS CXXFLAGS OBJCFLAGS LDFLAGS \
  CPPFLAGS PKG_CONFIG PKG_CONFIG_PATH PKG_CONFIG_LIBDIR PKG_CONFIG_SYSROOT_DIR DYLD_LIBRARY_PATH DYLD_FALLBACK_LIBRARY_PATH
export PATH="$tools/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"

log() { printf '[build-deps] %s\n' "$*" >&2; }

# fetch NAME VERSION URL SHA256 -> path of the verified archive
fetch() {
  local url="$3" sha="$4" file
  case "$url" in *.tar.gz|*.tar.xz|*.tar.bz2) ;; *) echo "unexpected archive: $url" >&2; exit 1 ;; esac
  file="$src_dir/$1-$2.tar.${url##*.tar.}"
  if [ ! -f "$file" ]; then
    log "download $1 $2"
    # (Said and ended here: fetch runs in $(...), where set -e does not act.)
    curl -fsSL --connect-timeout 30 --retry 5 --retry-all-errors --retry-delay 5 -o "$file.part" "$url" \
      || { rm -f "$file.part"; echo "build-deps: cannot download $url" >&2; exit 1; }
    mv "$file.part" "$file" || exit 1
  fi
  if ! echo "$sha  $file" | shasum -a 256 -c - >/dev/null 2>&1; then
    echo "build-deps: SHA-256 mismatch for $file (expected $sha); delete it to download again" >&2
    exit 1
  fi
  echo "$file"
}

# unpack ARCHIVE DEST: a fresh copy of the sources, top-level directory stripped.
unpack() {
  rm -rf "$2"; mkdir -p "$2"
  tar -xf "$1" -C "$2" --strip-components 1
}

# --package-sources DIR: the corresponding source of the bundled libraries. The build tools (pkgconf, nasm, ninja,
# meson, CMake) are not part of the app and are left out; everything the dylibs and the ffmpeg program are built from
# is in.
if [ -n "$package_dir" ]; then
  tools_here="$(cd "$(dirname "$0")" && pwd)"
  mkdir -p "$package_dir/sources" "$package_dir/patches"
  for spec in FRIBIDI FREETYPE HARFBUZZ LIBASS DAV1D LAME OGG VORBIS OPUS SVTAV1 FFMPEG LIBPLACEBO PL_GLAD PL_JINJA \
      PL_MARKUPSAFE PL_FAST_FLOAT PL_VULKAN_HEADERS MPV; do
    eval "pkg=(\"\${$spec[@]}\")"
    a="$(fetch "${pkg[@]}")"
    cp "$a" "$package_dir/sources/"
  done
  cp "$tools_here"/patches/*.patch "$package_dir/patches/"
  cp "$tools_here/build-deps.sh" "$package_dir/build-deps.sh"
  cat > "$package_dir/README.txt" <<EOF
Corresponding source of the libraries bundled in Lanterna.app (macOS)
=====================================================================

sources/       the exact source archives, one per library, from the official URLs listed in build-deps.sh
               (the script checks their SHA-256 sums; they are also in SHA256SUMS.txt). libplacebo's release
               archive leaves its git submodules empty: glad, jinja, markupsafe, fast_float and Vulkan-Headers
               are the commits its tag pins, unpacked into libplacebo's 3rdparty folder by the script.
patches/       the changes made to a source archive before building. mpv ${MPV[1]} has one upstream patch,
               mpv-0.42.0-view-without-vulkan.patch: mpv commit f32e7ef (a CAMetalLayer cast in
               video/out/mac/view.swift), which lets the Cocoa video output build without Vulkan. No other
               library is patched.
build-deps.sh  the script that builds all of it (versions, configure flags, patches), as used for the release:
               bash build-deps.sh builds a universal (arm64 + x86_64) libmpv into
               ~/Library/Caches/lanterna-deps/universal/lib. It needs Xcode's command line tools, python3 and curl;
               the other build tools (CMake among them) it downloads and builds itself.

Lanterna's own source, including this script, is at https://github.com/Franz-89/lanterna-player (macos/tools).
You may replace any of these libraries with your own build: the app loads them from Contents/Frameworks.
EOF
  (cd "$package_dir" && find sources patches build-deps.sh -type f | LC_ALL=C sort | xargs shasum -a 256 > SHA256SUMS.txt)
  log "source package written to $package_dir"
  exit 0
fi

# Stamps: a package is up to date when its stamp holds the same key (version + flags) and nothing before it in the
# same chain was rebuilt in this run.
up_to_date() { [ "${rebuilt_chain:-no}" = no ] && [ -f "$stamps/$1" ] && [ "$(cat "$stamps/$1")" = "$2" ]; }
done_stamp() { echo "$2" > "$stamps/$1"; }

# --- Host build tools ----------------------------------------------------------------------------------------------
build_tools() {
  local key a
  key="${PKGCONF[1]}"
  if ! up_to_date tool-pkgconf "$key"; then
    a="$(fetch "${PKGCONF[@]}")"; unpack "$a" "$work/tool-pkgconf"
    log "build pkgconf ${PKGCONF[1]}"
    (cd "$work/tool-pkgconf" && ./configure --prefix="$tools" --disable-shared --with-pkg-config-dir=/nonexistent \
      >"$work/tool-pkgconf.log" 2>&1 && make -j"$jobs" >>"$work/tool-pkgconf.log" 2>&1 \
      && make install >>"$work/tool-pkgconf.log" 2>&1)
    ln -sf pkgconf "$tools/bin/pkg-config"
    done_stamp tool-pkgconf "$key"
  fi
  key="${NASM[1]}"
  if ! up_to_date tool-nasm "$key"; then
    a="$(fetch "${NASM[@]}")"; unpack "$a" "$work/tool-nasm"
    log "build nasm ${NASM[1]}"
    (cd "$work/tool-nasm" && ./configure --prefix="$tools" >"$work/tool-nasm.log" 2>&1 \
      && make -j"$jobs" nasm ndisasm >>"$work/tool-nasm.log" 2>&1)
    cp "$work/tool-nasm/nasm" "$tools/bin/nasm"
    done_stamp tool-nasm "$key"
  fi
  key="${NINJA[1]}"
  if ! up_to_date tool-ninja "$key"; then
    a="$(fetch "${NINJA[@]}")"; unpack "$a" "$work/tool-ninja"
    log "build ninja ${NINJA[1]}"
    (cd "$work/tool-ninja" && "$PYTHON" configure.py --bootstrap >"$work/tool-ninja.log" 2>&1)
    cp "$work/tool-ninja/ninja" "$tools/bin/ninja"
    done_stamp tool-ninja "$key"
  fi
  key="${MESON[1]} $PYTHON"
  if ! up_to_date tool-meson "$key"; then
    a="$(fetch "${MESON[@]}")"; unpack "$a" "$tools/meson"
    printf '#!/bin/sh\nexec "%s" "%s/meson/meson.py" "$@"\n' "$PYTHON" "$tools" > "$tools/bin/meson"
    chmod +x "$tools/bin/meson"
    done_stamp tool-meson "$key"
  fi
  key="${CMAKE[1]}"
  if ! up_to_date tool-cmake "$key"; then
    a="$(fetch "${CMAKE[@]}")"; unpack "$a" "$work/tool-cmake"
    log "build cmake ${CMAKE[1]}"
    (cd "$work/tool-cmake" && ./bootstrap --prefix="$tools" --parallel="$jobs" -- -DCMAKE_USE_OPENSSL=OFF \
      -DCMAKE_BUILD_TYPE=Release "-DCMAKE_IGNORE_PREFIX_PATH=/opt/homebrew;/usr/local" >"$work/tool-cmake.log" 2>&1 \
      && make -j"$jobs" >>"$work/tool-cmake.log" 2>&1 && make install >>"$work/tool-cmake.log" 2>&1) \
      || { tail -40 "$work/tool-cmake.log" >&2; exit 1; }
    rm -rf "$work/tool-cmake"  # its build tree is large and the CI caches this folder
    done_stamp tool-cmake "$key"
  fi
}

# --- Per-architecture builds ---------------------------------------------------------------------------------------
# Every architecture is built with a meson cross file, arm64 included, so both go through the same path.
write_cross_file() {
  local arch="$1" prefix="$2" family
  if [ "$arch" = arm64 ]; then family=aarch64; else family=x86_64; fi
  cat > "$work/cross-$arch.ini" <<EOF
[binaries]
c = ['clang', '-arch', '$arch']
cpp = ['clang++', '-arch', '$arch']
objc = ['clang', '-arch', '$arch']
objcpp = ['clang++', '-arch', '$arch']
ar = 'ar'
strip = 'strip'
pkg-config = '$tools/bin/pkg-config'
nasm = '$tools/bin/nasm'

[properties]
pkg_config_libdir = ['$prefix/lib/pkgconfig']

[built-in options]
c_args = ['-mmacosx-version-min=$MIN_MACOS']
cpp_args = ['-mmacosx-version-min=$MIN_MACOS']
objc_args = ['-mmacosx-version-min=$MIN_MACOS']
objcpp_args = ['-mmacosx-version-min=$MIN_MACOS']
c_link_args = ['-mmacosx-version-min=$MIN_MACOS']
cpp_link_args = ['-mmacosx-version-min=$MIN_MACOS']
objc_link_args = ['-mmacosx-version-min=$MIN_MACOS']
objcpp_link_args = ['-mmacosx-version-min=$MIN_MACOS']

[host_machine]
system = 'darwin'
subsystem = 'macos'
kernel = 'xnu'
cpu_family = '$family'
cpu = '$family'
endian = 'little'
EOF
}

# meson_pkg ARCH NAME SRC_DIR [meson options...]
meson_pkg() {
  local arch="$1" name="$2" src="$3"; shift 3
  local build="$work/$arch/$name-build" logf="$work/$arch/$name.log"
  rm -rf "$build"
  log "[$arch] $name"
  if ! { meson setup "$build" "$src" --cross-file "$work/cross-$arch.ini" --prefix="$prefix" --libdir=lib \
           --buildtype=release --default-library=shared --wrap-mode=nofallback "$@" \
         && ninja -C "$build" -j"$jobs" && ninja -C "$build" install; } >"$logf" 2>&1; then
    echo "build-deps: $name ($arch) failed, last lines of $logf:" >&2
    tail -40 "$logf" >&2
    exit 1
  fi
}

# cmake_pkg ARCH NAME SRC_DIR [cmake options...]: shared libraries with absolute install names, as meson and
# libtool write them (merge() turns them into @rpath).
cmake_pkg() {
  local arch="$1" name="$2" src="$3"; shift 3
  local build="$work/$arch/$name-build" logf="$work/$arch/$name.log"
  rm -rf "$build"
  log "[$arch] $name"
  if ! { cmake -S "$src" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" \
           -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_INSTALL_NAME_DIR="$prefix/lib" -DBUILD_SHARED_LIBS=ON \
           -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ -DCMAKE_OSX_ARCHITECTURES="$arch" \
           -DCMAKE_OSX_DEPLOYMENT_TARGET="$MIN_MACOS" -DCMAKE_OSX_SYSROOT="$SDKROOT" -DCMAKE_PREFIX_PATH="$prefix" \
           "-DCMAKE_IGNORE_PREFIX_PATH=/opt/homebrew;/usr/local" -DCMAKE_POLICY_VERSION_MINIMUM=3.5 "$@" \
         && cmake --build "$build" -j"$jobs" && cmake --install "$build"; } >"$logf" 2>&1; then
    echo "build-deps: $name ($arch) failed, last lines of $logf:" >&2
    tail -40 "$logf" >&2
    exit 1
  fi
}

# The options below are part of each package's stamp key: changing them rebuilds that package and the ones after it.
FRIBIDI_OPTS=(-Ddocs=false -Dbin=false -Dtests=false)
FREETYPE_OPTS=(-Dbrotli=disabled -Dbzip2=disabled -Dharfbuzz=disabled -Dpng=disabled -Dzlib=internal -Dtests=disabled)
HARFBUZZ_OPTS=(-Dglib=disabled -Dgobject=disabled -Dcairo=disabled -Dchafa=disabled -Dpng=disabled -Dzlib=disabled
  -Dicu=disabled -Dgraphite=disabled -Dgraphite2=disabled -Dfreetype=enabled -Dfontations=disabled -Dgdi=disabled
  -Ddirectwrite=disabled -Dcoretext=disabled -Dharfrust=disabled -Dkbts=disabled -Dwasm=disabled -Draster=disabled
  -Dvector=disabled -Dgpu=disabled -Dgpu_demo=disabled -Dsubset=disabled -Dtests=disabled -Dintrospection=disabled
  -Ddocs=disabled -Dutilities=disabled -Dbenchmark=disabled)
LIBASS_OPTS=(-Dfontconfig=disabled -Ddirectwrite=disabled -Dcoretext=enabled -Dlibunibreak=disabled -Dasm=enabled
  -Drequire-system-font-provider=true -Dtest=disabled -Dcompare=disabled -Dprofile=disabled -Dfuzz=disabled
  -Dcheckasm=disabled)
DAV1D_OPTS=(-Denable_asm=true -Denable_tools=false -Denable_examples=false -Denable_tests=false -Denable_docs=false)
# Encoder libraries, shared like the others. LAME without its frontend and MP3 decoder (FFmpeg decodes MP3 itself);
# its SSE and NEON intrinsics are detected by its configure. SVT-AV1 is the encoder alone, with its assembly (nasm on
# x86_64, NEON on arm64).
LAME_OPTS=(--enable-shared --disable-static --disable-frontend --disable-decoder)
OGG_OPTS=(-DBUILD_TESTING=OFF -DINSTALL_DOCS=OFF)
VORBIS_OPTS=(-DBUILD_TESTING=OFF)
OPUS_OPTS=(-Dtests=disabled -Dextra-programs=disabled -Ddocs=disabled)
SVTAV1_OPTS=(-DBUILD_APPS=OFF -DBUILD_TESTING=OFF -DSVT_AV1_LTO=OFF)
# Decoding: every LGPL decoder, demuxer, parser and filter stays (the formats in VideoFiles.extensions and their
# audio). Encoders and muxers only for what Lanterna needs: MJPEG and PNG (screenshots, thumbnails); for file
# conversion MP3 (LAME), AAC, FLAC, ALAC, Opus, Vorbis, 16 and 24-bit PCM, AV1 (SVT-AV1), GIF and MP4 subtitles,
# muxed to MP3, FLAC, M4A, Opus, OGG, WAV, AIFF, MKV, MOV, MP4, WebM, GIF and an image pipe; and, for casting
# to a TV, AAC/AC-3 audio, text subtitles (WebVTT, SRT) and VideoToolbox hardware video (no x264, which is GPL),
# muxed to MPEG-TS, MP4, HLS, WebVTT, SRT and ADTS, plus 16 kHz PCM in WAV (the speech recognizer's chunks). The
# `ffmpeg` command-line program is built from the same configure (--enable-ffmpeg) and linked to the same dylibs, so
# the app converts files for the TV with it (Contents/Frameworks/ffmpeg); it is the only program. libass gives it
# the subtitles filter (burnt-in subtitles). Network input is limited to what playing an address needs: the http,
# https, httpproxy, tcp, tls and crypto protocols (crypto is HLS's AES-128), so mpv plays http(s) files, HLS and
# DASH; the other protocols are file, pipe, subfile and data. TLS goes through macOS itself (Secure Transport,
# --enable-securetransport): no TLS library is bundled, and the licence stays LGPL. DASH manifests use FFmpeg's
# libxml2 demuxer, linked to the system libxml2 of the SDK (/usr/lib/libxml2.2.dylib, on every supported macOS, both
# architectures); its .pc file is written before configure, since the SDK ships none. The S/PDIF muxer is what mpv's
# audio-spdif uses to pass AC-3, E-AC-3, DTS, DTS-HD and TrueHD untouched to an amplifier. No devices.
# VideoToolbox gives hardware decoding and encoding, AudioToolbox the system audio codecs. --disable-autodetect keeps the result the same on every Mac whatever is installed. No iconv: mpv converts
# subtitle charsets itself (and FFmpeg's configure, with autodetection off, enables it without linking libiconv).
# verify_ffmpeg requires every name of these two lists in the finished build.
FFMPEG_ENCODERS=mjpeg,png,aac,ac3,webvtt,srt,h264_videotoolbox,hevc_videotoolbox,pcm_s16le,libmp3lame,flac,alac,libopus,libvorbis,pcm_s24le,pcm_s16be,pcm_s24be,movtext,gif,libsvtav1
FFMPEG_MUXERS=mpegts,mp4,hls,webvtt,srt,adts,wav,spdif,mp3,flac,ipod,opus,ogg,aiff,matroska,mov,webm,gif,image2pipe
FFMPEG_OPTS=(--disable-autodetect --disable-programs --enable-ffmpeg --disable-doc --disable-avdevice --enable-network
  --enable-securetransport --enable-libxml2 --disable-encoders --enable-encoder="$FFMPEG_ENCODERS"
  --disable-muxers --enable-muxer="$FFMPEG_MUXERS" --disable-devices --disable-debug
  --disable-protocols --enable-protocol=file,pipe,subfile,data,http,https,httpproxy,tcp,tls,crypto
  --enable-pthreads --enable-zlib --enable-bzlib --disable-iconv --enable-videotoolbox --enable-audiotoolbox
  --enable-libdav1d --enable-libass --enable-libmp3lame --enable-libopus --enable-libvorbis --enable-libsvtav1
  --enable-shared --disable-static)
LIBPLACEBO_OPTS=(-Dopengl=enabled -Dvulkan=disabled -Dd3d11=disabled -Dglslang=disabled -Dshaderc=disabled
  -Dlcms=disabled -Dlibdovi=disabled -Dunwind=disabled -Dxxhash=disabled -Ddemos=false -Dtests=false)
# libmpv only, as the app uses it: render API on OpenGL (gl-cocoa) with VideoToolbox interop, CoreAudio output,
# no scripting (Lua, JavaScript, C plugins), no youtube-dl, no optical discs, no mpv window, media keys or touch bar
# (the app has its own). mpv's Cocoa layer, which gl-cocoa and the VideoToolbox interop need, includes a few Swift
# files: build_mpv passes swiftc the target architecture. -Dgpl=false keeps mpv itself LGPL.
# patches/: upstream mpv commits applied on top of the release (mpv 0.42.0 does not build with Cocoa but without
# Vulkan; fixed upstream by f32e7ef, after 0.42.0). Drop them when moving to a release that contains them.
MPV_OPTS=(-Dgpl=false -Dlibmpv=true -Dcplayer=false -Dtests=false -Dfuzzers=false -Dbuild-date=false
  -Dlua=disabled -Djavascript=disabled -Dcplugins=disabled -Dlibarchive=disabled -Dlibbluray=disabled
  -Ddvdnav=disabled -Dcdda=disabled -Ddvbin=disabled -Ddvda=disabled -Drubberband=disabled -Duchardet=disabled
  -Dzimg=disabled -Dlcms2=disabled -Djpeg=disabled -Dlibcurl=disabled -Dlibavdevice=disabled -Dvapoursynth=disabled
  -Dsdl2-audio=disabled -Dsdl2-video=disabled -Dsdl2-gamepad=disabled -Dopenal=disabled -Djack=disabled
  -Dpipewire=disabled -Dpulse=disabled -Dsubrandr=disabled -Dvulkan=disabled -Dshaderc=disabled
  -Dspirv-cross=disabled -Dx11=disabled -Dwayland=disabled -Degl=disabled -Dcaca=disabled -Dsixel=disabled
  -Dcocoa=enabled -Dgl=enabled -Dgl-cocoa=enabled -Dvideotoolbox-gl=enabled -Dvideotoolbox-pl=disabled
  -Dcoreaudio=enabled -Daudiounit=disabled -Davfoundation=disabled -Dswift-build=enabled -Dmacos-cocoa-cb=disabled
  -Dmacos-media-player=disabled -Dmacos-touchbar=disabled -Diconv=enabled -Dzlib=enabled
  -Dmanpage-build=disabled -Dhtml-build=disabled -Dpdf-build=disabled)

MPV_PATCHES=("$(cd "$(dirname "$0")" && pwd)/patches/mpv-0.42.0-view-without-vulkan.patch")

build_arch() {
  local arch="$1" a s
  prefix="$cache/prefix-$arch"
  rebuilt_chain=no
  mkdir -p "$work/$arch" "$prefix/lib/pkgconfig"
  write_cross_file "$arch" "$prefix"
  export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"

  # step NAME KEY: runs build_NAME when the stamp is stale; later packages then rebuild too.
  step() {
    if up_to_date "$arch-$1" "$2"; then return; fi
    rebuilt_chain=yes
    "build_$1"
    done_stamp "$arch-$1" "$2"
  }
  build_fribidi() { a="$(fetch "${FRIBIDI[@]}")"; unpack "$a" "$work/$arch/fribidi"
    meson_pkg "$arch" fribidi "$work/$arch/fribidi" "${FRIBIDI_OPTS[@]}"; }
  build_freetype() { a="$(fetch "${FREETYPE[@]}")"; unpack "$a" "$work/$arch/freetype"
    meson_pkg "$arch" freetype "$work/$arch/freetype" "${FREETYPE_OPTS[@]}"; }
  build_harfbuzz() { a="$(fetch "${HARFBUZZ[@]}")"; unpack "$a" "$work/$arch/harfbuzz"
    meson_pkg "$arch" harfbuzz "$work/$arch/harfbuzz" "${HARFBUZZ_OPTS[@]}"; }
  build_libass() { a="$(fetch "${LIBASS[@]}")"; unpack "$a" "$work/$arch/libass"
    meson_pkg "$arch" libass "$work/$arch/libass" "${LIBASS_OPTS[@]}"; }
  build_dav1d() { a="$(fetch "${DAV1D[@]}")"; unpack "$a" "$work/$arch/dav1d"
    meson_pkg "$arch" dav1d "$work/$arch/dav1d" "${DAV1D_OPTS[@]}"; }
  build_lame() {
    local src="$work/$arch/lame" logf="$work/$arch/lame.log" cpu="$arch"
    a="$(fetch "${LAME[@]}")"; unpack "$a" "$src"
    [ "$arch" = arm64 ] && cpu=aarch64
    log "[$arch] lame"
    if ! (cd "$src" && CC="clang -arch $arch" ./configure --prefix="$prefix" --host="$cpu-apple-darwin" \
          "${LAME_OPTS[@]}" && make -j"$jobs" && make install) >"$logf" 2>&1; then
      echo "build-deps: lame ($arch) failed, last lines of $logf:" >&2
      tail -40 "$logf" >&2
      exit 1
    fi
  }
  build_ogg() { a="$(fetch "${OGG[@]}")"; unpack "$a" "$work/$arch/libogg"
    cmake_pkg "$arch" libogg "$work/$arch/libogg" "${OGG_OPTS[@]}"; }
  build_vorbis() { a="$(fetch "${VORBIS[@]}")"; unpack "$a" "$work/$arch/libvorbis"
    cmake_pkg "$arch" libvorbis "$work/$arch/libvorbis" "${VORBIS_OPTS[@]}"; }
  build_opus() { a="$(fetch "${OPUS[@]}")"; unpack "$a" "$work/$arch/opus"
    meson_pkg "$arch" opus "$work/$arch/opus" "${OPUS_OPTS[@]}"; }
  build_svtav1() { a="$(fetch "${SVTAV1[@]}")"; unpack "$a" "$work/$arch/svt-av1"
    cmake_pkg "$arch" svt-av1 "$work/$arch/svt-av1" "${SVTAV1_OPTS[@]}" -DCMAKE_ASM_NASM_COMPILER="$tools/bin/nasm"; }
  build_ffmpeg() {
    local src="$work/$arch/ffmpeg" build="$work/$arch/ffmpeg-build" logf="$work/$arch/ffmpeg.log" cross=()
    a="$(fetch "${FFMPEG[@]}")"; unpack "$a" "$src"
    rm -rf "$build"; mkdir -p "$build"
    [ "$arch" = x86_64 ] && cross=(--enable-cross-compile --arch=x86_64 --target-os=darwin)
    log "[$arch] ffmpeg"
    # The SDK's libxml2 (headers and the libxml2.tbd stub), described for pkg-config.
    cat > "$prefix/lib/pkgconfig/libxml-2.0.pc" <<PC
Name: libXML
Description: libxml2 of the macOS SDK
Version: 2.9.13
Libs: -lxml2
Cflags: -I$SDKROOT/usr/include/libxml2
PC
    if ! (cd "$build" && "$src/configure" --prefix="$prefix" ${cross[@]+"${cross[@]}"} --cc="clang -arch $arch" \
          --cxx="clang++ -arch $arch" --objcc="clang -arch $arch" --x86asmexe="$tools/bin/nasm" \
          --pkg-config="$tools/bin/pkg-config" --extra-cflags="-mmacosx-version-min=$MIN_MACOS -I$prefix/include" \
          --extra-ldflags="-mmacosx-version-min=$MIN_MACOS -L$prefix/lib" "${FFMPEG_OPTS[@]}" \
          && make -j"$jobs" && make install) >"$logf" 2>&1; then
      echo "build-deps: ffmpeg ($arch) failed, last lines of $logf:" >&2
      tail -40 "$logf" >&2; tail -20 "$build/ffbuild/config.log" >&2 2>/dev/null || true
      exit 1
    fi
    # The licence FFmpeg's configure settled on, from its own summary: must be LGPL.
    grep -q "^License: LGPL version 2.1 or later" "$logf" \
      || { echo "build-deps: ffmpeg ($arch) is not LGPL 2.1+: $(grep '^License:' "$logf")" >&2; exit 1; }
  }
  build_libplacebo() {
    local src="$work/$arch/libplacebo" sub spec
    a="$(fetch "${LIBPLACEBO[@]}")"; unpack "$a" "$src"
    for sub in PL_GLAD PL_JINJA PL_MARKUPSAFE PL_FAST_FLOAT PL_VULKAN_HEADERS; do
      eval "spec=(\"\${$sub[@]}\")"
      a="$(fetch "${spec[@]}")"; unpack "$a" "$src/3rdparty/${spec[0]}"
    done
    meson_pkg "$arch" libplacebo "$src" "${LIBPLACEBO_OPTS[@]}"
  }
  build_mpv() { a="$(fetch "${MPV[@]}")"; unpack "$a" "$work/$arch/mpv"
    local p
    for p in "${MPV_PATCHES[@]}"; do patch -s -p1 -d "$work/$arch/mpv" < "$p"; done
    meson_pkg "$arch" mpv "$work/$arch/mpv" "${MPV_OPTS[@]}" "-Dswift-flags=-target $arch-apple-macos$MIN_MACOS"; }

  step fribidi "${FRIBIDI[1]} ${FRIBIDI_OPTS[*]}"
  step freetype "${FREETYPE[1]} ${FREETYPE_OPTS[*]}"
  step harfbuzz "${HARFBUZZ[1]} ${HARFBUZZ_OPTS[*]}"
  step libass "${LIBASS[1]} ${LIBASS_OPTS[*]}"
  step dav1d "${DAV1D[1]} ${DAV1D_OPTS[*]}"
  step lame "${LAME[1]} ${LAME_OPTS[*]}"
  step ogg "${OGG[1]} ${OGG_OPTS[*]}"
  step vorbis "${VORBIS[1]} ${VORBIS_OPTS[*]}"
  step opus "${OPUS[1]} ${OPUS_OPTS[*]}"
  step svtav1 "${SVTAV1[1]} ${SVTAV1_OPTS[*]}"
  step ffmpeg "${FFMPEG[1]} ${FFMPEG_OPTS[*]}"
  step libplacebo "${LIBPLACEBO[1]} ${PL_GLAD[1]} ${PL_JINJA[1]} ${PL_MARKUPSAFE[1]} ${PL_FAST_FLOAT[1]} ${PL_VULKAN_HEADERS[1]} ${LIBPLACEBO_OPTS[*]}"
  step mpv "${MPV[1]} ${MPV_OPTS[*]} $(cat "${MPV_PATCHES[@]}" | shasum -a 256 | cut -c1-16)"
  [ "$rebuilt_chain" = yes ] && any_rebuilt=yes
  return 0
}

# SVT-AV1 compiles in code of others that its own licence files do not name. Their notices, taken from its sources:
# svtav1_notices SVT_SRC_DIR DEST_FILE
# Callers test its status, which switches set -e off in here: every way to an incomplete notice fails by hand.
svtav1_notices() (
  set -uo pipefail
  cd "$1" || exit 1
  # The distinct copyright lines of the files, without the comment marks.
  holders() { grep -ah 'Copyright' "$@" | sed 's/^[ *;#\/]*//; s/[[:space:]]*$//' | LC_ALL=C sort -u; }
  dav1d=(Source/Lib/ASM_AVX2/{itx_avx2.asm,itx16_avx2.asm,mc_avx2.asm,mc16_avx2.asm,itx_hbd.h,itx_lbd.h}
    Source/Lib/ASM_NEON/{dav1d_asm.S,dav1d_util.S,itx.S,itx_lbd_neon.h})
  x86inc=(Source/Lib/ASM_AVX2/dav1d_x86inc.asm Source/Lib/ASM_SSE2/x86inc.asm)
  # holds TEXT FILE...: each file is there and still names that holder.
  holds() {
    local text="$1" f; shift
    for f in "$@"; do grep -q "$text" "$f" || { echo "svtav1_notices: $f is missing or does not say $text" >&2; exit 1; }; done
  }
  holds 'VideoLAN and dav1d authors' "${dav1d[@]}"
  holds 'x264 project' "${x86inc[@]}"
  holds 'Peter Goldsborough' Source/Lib/Codec/vector.c Source/Lib/Codec/vector.h
  holds 'Permission is hereby granted' third_party/safestringlib/LICENSE
  holds 'Copyright' third_party/safestringlib/*.[ch]
  others="$(grep -rl 'Patent License' Source/API Source/Lib | LC_ALL=C sort \
    | while IFS= read -r f; do grep -ah 'Copyright' "$f"; done | sed 's/^[ *;#\/]*//; s/[[:space:]]*$//' | LC_ALL=C sort -u)"
  [ -n "$others" ] || { echo "svtav1_notices: no file under SVT-AV1's own licences names a holder" >&2; exit 1; }
  {
    printf 'Code of other authors compiled into SVT-AV1.\n\n== Taken from dav1d (BSD-2-Clause)\n\n'
    holders "${dav1d[@]}"
    awk '!/^;/{exit} /All rights reserved/{text=1} text{sub(/^; ?/, ""); print}' "${dav1d[0]}"
    printf '\n== x86inc.asm, from x264 (ISC)\n\n'
    holders "${x86inc[@]}"
    awk '!/^;/{exit} {sub(/^;\*? ?/, ""); print}' "${x86inc[0]}"
    printf '\n== vector.c and vector.h (MIT)\n\n'
    sed -n '2,/^\*\//{/^\*\//!p;}' Source/Lib/Codec/vector.c
    printf '\n== safestringlib (MIT)\n\n'
    holders third_party/safestringlib/*.[ch]
    echo
    cat third_party/safestringlib/LICENSE
    printf '\n== Other holders named by files under the licences of SVT-AV1 (SVT-AV1-LICENSE*.md, PATENTS)\n\n'
    printf '%s\n' "$others"
  } > "$2" || exit 1
  # A source that moved its headers must not leave a notice without its text.
  grep -q 'Redistributions in binary form must reproduce' "$2" && grep -q 'Permission to use, copy, modify' "$2" \
    && grep -q 'Peter Goldsborough' "$2" && grep -q 'VideoLAN and dav1d authors' "$2"
)

# --- Universal merge -----------------------------------------------------------------------------------------------
# Each real dylib of the arm64 prefix is merged with its x86_64 twin; the version symlinks are recreated. Install
# names and references between the libraries become @rpath/<name>, with @loader_path as rpath, so the folder works
# on its own (LANTERNA_MPV_DLL can point at it) and bundle-libmpv.py can copy it into the app.
merge() {
  local first="${ARCHS[0]}" lib name dep args arch
  rm -rf "$out"; mkdir -p "$out/lib"
  for lib in "$cache/prefix-$first"/lib/*.dylib; do
    name="$(basename "$lib")"
    if [ -L "$lib" ]; then
      ln -s "$(readlink "$lib")" "$out/lib/$name"
      continue
    fi
    args=()
    for arch in "${ARCHS[@]}"; do
      [ -f "$cache/prefix-$arch/lib/$name" ] || { echo "build-deps: $name missing for $arch" >&2; exit 1; }
      args+=("$cache/prefix-$arch/lib/$name")
    done
    lipo -create "${args[@]}" -output "$out/lib/$name"
  done
  for lib in "$out"/lib/*.dylib; do
    [ -L "$lib" ] && continue
    name="$(basename "$lib")"
    strip -x "$lib"
    args=(-id "@rpath/$(basename "$(otool -arch "$first" -D "$lib" | sed -n 2p)")")
    for arch in "${ARCHS[@]}"; do
      while read -r dep; do
        case "$dep" in "$cache"/prefix-*) args+=(-change "$dep" "@rpath/$(basename "$dep")") ;; esac
      done < <(otool -arch "$arch" -L "$lib" | tail -n +2 | awk '{print $1}')
    done
    # (install_name_tool warns that the change invalidates the signature: it is signed again right after.)
    install_name_tool "${args[@]}" -add_rpath @loader_path "$lib" 2>&1 | { grep -v "invalidate the code signature" || true; } >&2
    codesign --force --sign - "$lib" 2>/dev/null
    for arch in "${ARCHS[@]}"; do
      if otool -arch "$arch" -L "$lib" | tail -n +2 | grep -q "$cache"; then
        echo "build-deps: $name ($arch) still references the build prefix" >&2; exit 1
      fi
    done
  done
  # The ffmpeg program: universal, its dylibs by @rpath (the folder next to bin/ holds them).
  mkdir -p "$out/bin"
  args=()
  for arch in "${ARCHS[@]}"; do args+=("$cache/prefix-$arch/bin/ffmpeg"); done
  lipo -create "${args[@]}" -output "$out/bin/ffmpeg"
  strip -x "$out/bin/ffmpeg"
  args=()
  for arch in "${ARCHS[@]}"; do
    while read -r dep; do
      case "$dep" in "$cache"/prefix-*) args+=(-change "$dep" "@rpath/$(basename "$dep")") ;; esac
    done < <(otool -arch "$arch" -L "$out/bin/ffmpeg" | tail -n +2 | awk '{print $1}')
  done
  install_name_tool "${args[@]}" -add_rpath @loader_path/../lib "$out/bin/ffmpeg" 2>&1 | { grep -v "invalidate the code signature" || true; } >&2
  codesign --force --sign - "$out/bin/ffmpeg" 2>/dev/null
  for arch in "${ARCHS[@]}"; do
    if otool -arch "$arch" -L "$out/bin/ffmpeg" | tail -n +2 | grep -q "$cache"; then
      echo "build-deps: ffmpeg ($arch) still references the build prefix" >&2; exit 1
    fi
  done
  # Licence texts of everything in the folder, for the app's Resources.
  mkdir -p "$out/licenses"
  local w="$work/${ARCHS[0]}"
  cp "$w/mpv/LICENSE.LGPL" "$out/licenses/mpv-LICENSE.LGPL"
  cp "$w/mpv/Copyright" "$out/licenses/mpv-Copyright"
  cp "$w/ffmpeg/COPYING.LGPLv2.1" "$out/licenses/ffmpeg-COPYING.LGPLv2.1"
  cp "$w/ffmpeg/LICENSE.md" "$out/licenses/ffmpeg-LICENSE.md"
  cp "$w/libplacebo/LICENSE" "$out/licenses/libplacebo-LICENSE"
  cp "$w/libass/COPYING" "$out/licenses/libass-COPYING"
  cp "$w/freetype/LICENSE.TXT" "$out/licenses/freetype-LICENSE.TXT"
  cp "$w/freetype/docs/FTL.TXT" "$out/licenses/freetype-FTL.TXT"
  cp "$w/harfbuzz/COPYING" "$out/licenses/harfbuzz-COPYING"
  cp "$w/fribidi/COPYING" "$out/licenses/fribidi-COPYING"
  cp "$w/dav1d/COPYING" "$out/licenses/dav1d-COPYING"
  cp "$w/lame/COPYING" "$out/licenses/lame-COPYING"
  cp "$w/lame/LICENSE" "$out/licenses/lame-LICENSE"
  cp "$w/libogg/COPYING" "$out/licenses/libogg-COPYING"
  cp "$w/libvorbis/COPYING" "$out/licenses/libvorbis-COPYING"
  cp "$w/opus/COPYING" "$out/licenses/opus-COPYING"
  cp "$w/svt-av1/LICENSE.md" "$out/licenses/SVT-AV1-LICENSE.md"
  cp "$w/svt-av1/LICENSE-BSD2.md" "$out/licenses/SVT-AV1-LICENSE-BSD2.md"
  cp "$w/svt-av1/PATENTS.md" "$out/licenses/SVT-AV1-PATENTS.md"
  cp "$w/svt-av1/third_party/fastfeat/LICENSE" "$out/licenses/SVT-AV1-fastfeat-LICENSE"
  svtav1_notices "$w/svt-av1" "$out/licenses/SVT-AV1-NOTICES.txt" \
    || { echo "build-deps: the notices of SVT-AV1's third-party code are incomplete" >&2; exit 1; }
  # What libplacebo's 3rdparty folder adds (a missing file stops the build: cp fails under set -e).
  local pl="$w/libplacebo/3rdparty"
  cp "$pl/fast_float/LICENSE-MIT" "$out/licenses/fast_float-LICENSE-MIT"
  cp "$pl/fast_float/LICENSE-APACHE" "$out/licenses/fast_float-LICENSE-APACHE"
  cp "$pl/Vulkan-Headers/LICENSE.md" "$out/licenses/Vulkan-Headers-LICENSE.md"
  cp "$pl/Vulkan-Headers/LICENSES/Apache-2.0.txt" "$out/licenses/Vulkan-Headers-LICENSE-Apache-2.0.txt"
  cp "$pl/glad/LICENSE" "$out/licenses/glad-LICENSE"
  cp "$pl/jinja/LICENSE.txt" "$out/licenses/jinja-LICENSE.txt"
  cp "$pl/markupsafe/LICENSE.txt" "$out/licenses/markupsafe-LICENSE.txt"
  cat > "$out/licenses/README.txt" <<EOF
Lanterna bundles libmpv and the libraries below as separate dynamic libraries (Contents/Frameworks), plus the
ffmpeg command-line tool of the same FFmpeg build (it converts files for a TV), built from their official
source releases by macos/tools/build-deps.sh. mpv carries one upstream patch (commit f32e7ef of mpv, a
CAMetalLayer cast in video/out/mac/view.swift: macos/tools/patches/mpv-0.42.0-view-without-vulkan.patch); the
other libraries are unmodified. Network playback uses macOS's own TLS (Secure Transport) and XML library
(libxml2) from the system, which are not bundled. libmpv, FFmpeg, libplacebo, FriBidi and LAME are under the GNU Lesser General Public
License 2.1 or later (LAME: 2.0 or later); you may replace them with your own builds. SVT-AV1 also comes with the
Alliance for Open Media Patent License 1.0 (SVT-AV1-PATENTS.md); the notices of the code of others inside it (from
dav1d, x264 and more) are in SVT-AV1-NOTICES.txt.

mpv ${MPV[1]} (LGPL-2.1-or-later, built with -Dgpl=false)          ${MPV[2]}
FFmpeg ${FFMPEG[1]} (LGPL-2.1-or-later, no GPL or nonfree parts)    ${FFMPEG[2]}
libplacebo ${LIBPLACEBO[1]} (LGPL-2.1-or-later)                    ${LIBPLACEBO[2]}
FriBidi ${FRIBIDI[1]} (LGPL-2.1-or-later)                          ${FRIBIDI[2]}
libass ${LIBASS[1]} (ISC)                                          ${LIBASS[2]}
HarfBuzz ${HARFBUZZ[1]} (MIT)                                      ${HARFBUZZ[2]}
FreeType ${FREETYPE[1]} (FreeType License)                         ${FREETYPE[2]}
dav1d ${DAV1D[1]} (BSD-2-Clause)                                   ${DAV1D[2]}
LAME ${LAME[1]} (LGPL-2.0-or-later, MP3 encoder)                   ${LAME[2]}
libogg ${OGG[1]} (BSD-3-Clause)                                    ${OGG[2]}
libvorbis ${VORBIS[1]} (BSD-3-Clause)                              ${VORBIS[2]}
Opus ${OPUS[1]} (BSD-3-Clause)                                     ${OPUS[2]}
SVT-AV1 ${SVTAV1[1]} (BSD-3-Clause-Clear and AOM Patent License 1.0)  ${SVTAV1[2]}

Portions of this software are copyright (C) The FreeType Project (www.freetype.org). All rights reserved.
EOF
}

# The result, checked at every run (a cached one too): for every architecture, every encoder and muxer of the lists,
# the assembly of FFmpeg and SVT-AV1, and the LGPL. What the FFmpeg build configured is read for both slices; the slices this Mac can run
# are also asked.
verify_ffmpeg() {
  local arch name kind build simd svt_object version encoders muxers ffmpeg="$out/bin/ffmpeg"
  fail() { echo "build-deps: ffmpeg ($arch) $*" >&2; exit 1; }
  for arch in "${ARCHS[@]}"; do
    build="$work/$arch/ffmpeg-build"
    lipo "$ffmpeg" -verify_arch "$arch" || fail "is not in $ffmpeg"
    for kind in ENCODER MUXER; do
      if [ "$kind" = ENCODER ]; then name="$FFMPEG_ENCODERS"; else name="$FFMPEG_MUXERS"; fi
      for name in ${name//,/ }; do
        grep -q "^#define CONFIG_$(echo "$name" | tr '[:lower:]' '[:upper:]')_$kind 1\$" "$build/config_components.h" \
          || fail "was configured without the $name $kind"
      done
    done
    # (SVT-AV1 has no such switch to read: one of its assembly files must have been compiled.)
    if [ "$arch" = x86_64 ]; then simd=HAVE_X86ASM svt_object=itx_avx2.asm.o; else simd=HAVE_NEON svt_object=itx.S.o; fi
    grep -q "^#define $simd 1\$" "$build/config.h" || fail "was configured without assembly ($simd)"
    [ -n "$(find "$work/$arch/svt-av1-build" -name "$svt_object")" ] \
      || fail "links an SVT-AV1 built without its assembly (no $svt_object)"

    if ! arch "-$arch" /usr/bin/true 2>/dev/null; then
      log "[$arch] this Mac cannot run the slice: checked its configure results only"
      continue
    fi
    version="$(arch "-$arch" "$ffmpeg" -hide_banner -version)" || fail "does not run"
    case "$version" in *--enable-gpl*|*--enable-nonfree*|*--enable-version3*) fail "is not plain LGPL" ;; esac
    encoders="$(arch "-$arch" "$ffmpeg" -hide_banner -encoders)"
    for name in ${FFMPEG_ENCODERS//,/ }; do
      [ "$name" = movtext ] && name=mov_text  # what configure calls movtext
      grep -qE "^ [A-Z.]+ $name " <<< "$encoders" || fail "has no $name encoder"
    done
    muxers="$(arch "-$arch" "$ffmpeg" -hide_banner -muxers)"
    for name in ${FFMPEG_MUXERS//,/ }; do
      grep -qE "^ [D ]E +$name " <<< "$muxers" || fail "has no $name muxer"
    done
    log "[$arch] every encoder and muxer is there"
  done
}

start=$(date +%s)
build_tools
any_rebuilt=no
for arch in "${ARCHS[@]}"; do build_arch "$arch"; done
if [ "$any_rebuilt" = yes ] || [ ! -f "$out/lib/libmpv.2.dylib" ] || [ ! -f "$out/bin/ffmpeg" ] || [ ! -f "$out/licenses/glad-LICENSE" ]; then
  log "merge into universal dylibs"
  merge
fi
verify_ffmpeg
size=$(du -sk "$out/lib" | cut -f1)
log "done in $(( $(date +%s) - start )) s: $out/lib ($(( size / 1024 )) MB, $(lipo -archs "$out/lib/libmpv.2.dylib"))"
