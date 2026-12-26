#!/usr/bin/env bash
# Builds an LGPL libmpv-2.dll for Lanterna on Windows from pinned source releases: one x64 DLL with libplacebo, libass,
# uchardet, ... linked in statically, plus FFmpeg as shared DLLs (avcodec, avformat, avutil, avfilter, swscale,
# swresample) that libmpv-2.dll and a small ffmpeg.exe both use. Everything depends only on Windows system DLLs and
# on each other.
#
# Usage (MSYS2 UCRT64 shell):  libmpv/build-libmpv.sh [--jobs N] [--clean]
#   Output:  $LANTERNA_DEPS_DIR/out/libmpv-2.dll, the FFmpeg DLLs (av*-N.dll, swscale-N.dll, swresample-N.dll),
#            ffmpeg.exe, libmpv.dll.a, include/mpv/*.h, licenses/ (texts + README). Ship all the DLLs and ffmpeg.exe
#            in one folder.
#   Cache:   $LANTERNA_DEPS_DIR, default %LOCALAPPDATA%\lanterna-deps (downloads, per-package builds, stamps).
#   Idempotent: a package is rebuilt only when its version, flags or the compiler change (or a package before it
#   was rebuilt); a second run with nothing to do takes a few seconds. --clean removes everything but downloads.
#   Tools needed from MSYS2 (pacman -S --needed): mingw-w64-ucrt-x86_64-{gcc,binutils,meson,ninja,nasm,pkgconf,
#   cmake,python} make curl tar patch diffutils xz bzip2, plus Rust (rustup, with the x86_64-pc-windows-gnu target:
#   `rustup target add x86_64-pc-windows-gnu`) for libdovi. They are build tools only: no MSYS2 library is linked
#   (compiler search paths put our prefix first, pkg-config only sees our prefix, FFmpeg's autodetect is off).
#
# Licence: the result is LGPL-2.1-or-later as a whole. FFmpeg is configured without --enable-gpl, --enable-version3
# and --enable-nonfree (the script fails if configure reports another licence; the GPU encoders only need the
# header-only AMF SDK and ffnvcodec headers, both MIT, and Media Foundation is part of Windows), mpv with -Dgpl=false
# (the script checks that the built DLL reports it); the other libraries are LGPL or permissive (MIT, BSD, ISC, zlib,
# Apache-2.0, FreeType licence). FFmpeg being separate DLLs lets users replace it with their own build, as the LGPL
# asks; this script and the pinned sources are the way to rebuild everything (the offer of the sources goes with the
# binaries, see licenses/README.txt). QSV (Intel) encoders are not built: libvpl 2.17 does not compile with mingw.
set -euo pipefail

# --- Arguments and environment -------------------------------------------------------------------------------------
[ "${MSYSTEM:-}" = UCRT64 ] || { echo "build-libmpv: run this in an MSYS2 UCRT64 shell (MSYSTEM=UCRT64)" >&2; exit 1; }
jobs="$(nproc)"
clean=no
while [ $# -gt 0 ]; do
  case "$1" in
    --jobs) jobs="$2"; shift 2 ;;
    --clean) clean=yes; shift ;;
    *) echo "usage: $0 [--jobs N] [--clean]" >&2; exit 2 ;;
  esac
done

# (%LOCALAPPDATA%: some launchers drop the variable from the MSYS2 login shell, then ask Windows for the folder.)
local_appdata="${LOCALAPPDATA:+$(cygpath -u "$LOCALAPPDATA")}"
cache="${LANTERNA_DEPS_DIR:-${local_appdata:-$(cygpath -u -F 28)}/lanterna-deps}"
cache="$(cygpath -u "$cache")"
src_dir="$cache/src"; work="$cache/work"; stamps="$cache/stamps"; out="$cache/out"; prefix_u="$cache/prefix"
if [ "$clean" = yes ]; then
  for d in "$work" "$stamps" "$out" "$prefix_u" "$cache/tools"; do
    case "$d" in "$cache"/*) rm -rf "$d" ;; *) echo "build-libmpv: refusing to remove $d" >&2; exit 1 ;; esac
  done
fi
mkdir -p "$src_dir" "$work" "$stamps" "$prefix_u/lib/pkgconfig" "$prefix_u/include"

# Native (mixed, C:/...) form of the paths handed to Windows programs.
P="$(cygpath -m "$prefix_u")"
W="$(cygpath -m "$work")"

# Rust (cargo, rustup) lives in the Windows user's profile, outside MSYS2's PATH.
cargo_bin="$(dirname "$(command -v cargo 2>/dev/null || echo "$(cygpath -u -F 40)/.cargo/bin/cargo")")"

for tool in gcc g++ ar strip objdump meson ninja nasm pkgconf cmake python make curl tar patch sha256sum xz bzip2; do
  command -v "$tool" >/dev/null || { echo "build-libmpv: $tool not found (see the package list at the top)" >&2; exit 1; }
done

# Only the MSYS2 toolchain and tools; our prefix comes before the toolchain's own include and library directories,
# and pkg-config sees nothing but our prefix.
unset CFLAGS CXXFLAGS LDFLAGS CPPFLAGS PKG_CONFIG C_INCLUDE_PATH CPLUS_INCLUDE_PATH
tools_bin="$cache/tools/bin"; mkdir -p "$tools_bin"
export PATH="/ucrt64/bin:/usr/bin:$tools_bin:$cargo_bin"
export CPATH="$P/include"
export LIBRARY_PATH="$P/lib"
export PKG_CONFIG_LIBDIR="$P/lib/pkgconfig"
export PKG_CONFIG_PATH=""
for tool in cargo rustup; do
  command -v "$tool" >/dev/null || { echo "build-libmpv: $tool not found (install Rust with rustup)" >&2; exit 1; }
done
# Windows tools (cmake, called by meson) want a home directory; some launchers drop USERPROFILE.
export USERPROFILE="${USERPROFILE:-$(cygpath -w -F 40)}"

log() { printf '[build-libmpv] %s\n' "$*" >&2; }
fail() { echo "build-libmpv: $*" >&2; exit 1; }

# --- Pinned sources: name version url sha256 (official release URLs of each project) -------------------------------
ZLIB=(zlib 1.3.2 https://github.com/madler/zlib/releases/download/v1.3.2/zlib-1.3.2.tar.xz
  d7a0654783a4da529d1bb793b7ad9c3318020af77667bcae35f95d0e42a792f3)
ICONV=(libiconv 1.18 https://ftp.gnu.org/gnu/libiconv/libiconv-1.18.tar.gz
  3b08f5f4f9b4eb82f151a7040bfd6fe6c6fb922efe4b1659c66ea933276965e8)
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
LCMS2=(lcms2 2.20 https://github.com/mm2/Little-CMS/releases/download/lcms2.20/lcms2-2.20.tar.gz
  18ff5504fa9cc8a2b1f3591180d90ead16c8a2ea78e530523b46eab70e1ca6b9)
# SPIRV-Cross (HLSL output of libplacebo's and mpv's D3D11 backends) and shaderc (GLSL -> SPIR-V). shaderc's release
# archive has no dependencies: these are the commits its v2026.5 DEPS file pins (glslang, SPIRV-Tools, SPIRV-Headers).
SPVCROSS=(SPIRV-Cross vulkan-sdk-1.4.370.0
  https://github.com/KhronosGroup/SPIRV-Cross/archive/refs/tags/vulkan-sdk-1.4.370.0.tar.gz
  b18cbcbc564ba21853e2d77956de949157cf70cf50928a7f97a5287e70494093)
SHADERC=(shaderc 2026.5 https://github.com/google/shaderc/archive/refs/tags/v2026.5.tar.gz
  3fc77a44b18ab866009575675fb0cfd0c2953677d78d78e99b787f898c8b0d4b)
SC_GLSLANG=(glslang d1af4663be4afac702c852479b233a93272165b9
  https://github.com/KhronosGroup/glslang/archive/d1af4663be4afac702c852479b233a93272165b9.tar.gz
  74806a9792383a064bff66be49fa205aaef241a13b4fb517ccb3a41b0a089413)
SC_SPVTOOLS=(spirv-tools bae21b0eccf2959ae63addd37723403a30eb1070
  https://github.com/KhronosGroup/SPIRV-Tools/archive/bae21b0eccf2959ae63addd37723403a30eb1070.tar.gz
  a8dc95612d2d8f75b3b5a71030043f3bfb72e5038c446d6ca49a997b50482521)
SC_SPVHEADERS=(spirv-headers fb1379425b16e58dcbdda7be0f8604a7f5cdce78
  https://github.com/KhronosGroup/SPIRV-Headers/archive/fb1379425b16e58dcbdda7be0f8604a7f5cdce78.tar.gz
  392a1bdee677e72186fa1bebca50231bc66a3c266ea3288a8aec5f2ff61e0074)
LIBXML2=(libxml2 2.15.3 https://download.gnome.org/sources/libxml2/2.15/libxml2-2.15.3.tar.xz
  78262a6e7ac170d6528ebfe2efccdf220191a5af6a6cd61ea4a9a9a5042c7a07)
FFMPEG=(ffmpeg 9.1 https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
  1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433)
# Encoder libraries of FFmpeg, static inside avcodec: LAME (MP3, LGPL-2.0+), Opus, Ogg and Vorbis (BSD-3-Clause),
# SVT-AV1 (AV1, BSD-3-Clause-Clear with the AOM patent licence). SVT-AV1 publishes no checksum for its archive.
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
# Header-only build dependencies of FFmpeg's AMD (AMF) and NVIDIA (NVENC) encoders, both MIT: nothing of them is
# linked, the encoders load the vendor's driver library (amfrt64.dll, nvEncodeAPI64.dll) when they are used.
AMF=(AMF-headers v1.5.3 https://github.com/GPUOpen-LibrariesAndSDKs/AMF/releases/download/v1.5.3/AMF-headers-v1.5.3.tar.gz
  0f521ad98041f8001147cded4a660127f18b1c27a801a5cd691bda1fa48381be)
FFNVCODEC=(nv-codec-headers n13.1.15.0 https://github.com/FFmpeg/nv-codec-headers/archive/refs/tags/n13.1.15.0.tar.gz
  2255bc74d038b95aa4be30f5f66322c2176acbdb90ada1851db6993536fbeaf7)
LIBPLACEBO=(libplacebo 7.387.0 https://code.videolan.org/videolan/libplacebo/-/archive/v7.387.0/libplacebo-v7.387.0.tar.bz2
  14ceeeb14d1c08fcdb1a782a06129da11f842c6fddbf3a43c1c4061406ad03d2)
# libplacebo's release archive leaves its git submodules empty; these are the commits its v7.387.0 tag pins. Only
# fast_float (number parser) and the Vulkan headers (to compile its Vulkan stubs, no Vulkan code is linked) are
# needed: the OpenGL backend (glad, jinja, markupsafe) is off.
PL_FAST_FLOAT=(fast_float 97b54ca9e75f5303507699d27c6b4f4efe4641a1
  https://github.com/fastfloat/fast_float/archive/97b54ca9e75f5303507699d27c6b4f4efe4641a1.tar.gz
  2b132274539286e41f37857cac22aa8441d21bd86d55de825a3342b149f66801)
PL_VULKAN_HEADERS=(Vulkan-Headers 74d8a6cb930c68ef617b202c3ff3c59d919e086b
  https://github.com/KhronosGroup/Vulkan-Headers/archive/74d8a6cb930c68ef617b202c3ff3c59d919e086b.tar.gz
  75967a8288ff16044a86d1af462b96d2e75c435937efb75f2bb4102ab0382f29)
# uchardet is tri-licensed (MPL-1.1, GPL-2.0+, LGPL-2.1+): used here under LGPL-2.1+.
UCHARDET=(uchardet 0.0.8 https://www.freedesktop.org/software/uchardet/releases/uchardet-0.0.8.tar.xz
  e97a60cfc00a1c147a674b097bb1422abd9fa78a2d9ce3f3fdcc2e78a34ac5f0)
# libdovi: the C API of dovi_tool's dolby_vision crate (MIT), built with cargo-c. Its Rust dependencies come from
# crates.io as pinned by the Cargo.lock of this tag (cargo --locked).
LIBDOVI=(libdovi 3.4.0 https://github.com/quietvoid/dovi_tool/archive/refs/tags/libdovi-3.4.0.tar.gz
  8eac4d1c3134f53e8eb216db6450307a737425844113e480d1e9713c142a9fa2)
CARGO_C_VERSION="0.10.28+cargo-0.101.0"
MPV=(mpv 0.42.0 https://github.com/mpv-player/mpv/archive/refs/tags/v0.42.0.tar.gz
  bcfebbfa2b65a6d88dc97ea18117831072373e38b5785a2afb874ed4df5070dd)

# fetch NAME VERSION URL SHA256 -> path of the verified archive
fetch() {
  local url="$3" sha="$4" file
  case "$url" in *.tar.gz|*.tar.xz|*.tar.bz2) ;; *) fail "unexpected archive: $url" ;; esac
  file="$src_dir/$1-$2.tar.${url##*.tar.}"
  if [ ! -f "$file" ]; then
    log "download $1 $2"
    # (Said and ended here: fetch runs in $(...), where set -e does not act.)
    curl -fsSL --connect-timeout 30 --retry 5 --retry-all-errors --retry-delay 5 -o "$file.part" "$url" \
      || { rm -f "$file.part"; fail "cannot download $url"; }
    mv "$file.part" "$file" || fail "cannot move $file.part"
  fi
  echo "$sha  $file" | sha256sum -c - >/dev/null 2>&1 \
    || fail "SHA-256 mismatch for $file (expected $sha); delete it to download again"
  echo "$file"
}

# unpack ARCHIVE DEST: a fresh copy of the sources, top-level directory stripped.
unpack() { rm -rf "${2:?}"; mkdir -p "$2"; tar -xf "$1" -C "$2" --strip-components 1; }

# fetch_unpack SPEC_ARRAY_NAME DEST
fetch_unpack() { local -n spec="$1"; local a; a="$(fetch "${spec[@]}")"; unpack "$a" "$2"; }

# run_logged NAME CMD...: runs with its output in $work/NAME.log; on failure shows the tail of it.
run_logged() {
  local name="$1"; shift
  if ! "$@" >"$work/$name.log" 2>&1 </dev/null; then
    echo "build-libmpv: $name failed, last lines of $work/$name.log:" >&2
    tail -40 "$work/$name.log" >&2
    exit 1
  fi
}

# --- Build helpers -------------------------------------------------------------------------------------------------
# Meson native files: static libraries, pkg-config always asked for the static (Libs.private) link line.
write_native() { # FILE LINK_ARGS (meson list syntax, C) CXX_LINK_ARGS
  cat > "$1" <<EOF
[binaries]
c = 'gcc'
cpp = 'g++'
ar = 'ar'
strip = 'strip'
pkg-config = ['pkgconf', '--static']
nasm = 'nasm'
# (--use-temp-file: windres' default of piping the preprocessor fails when there is no console, as in CI.)
windres = ['windres', '--use-temp-file']

[built-in options]
c_link_args = [$2]
cpp_link_args = [$3]
EOF
}
write_native "$work/native.ini" "'-static-libgcc'" "'-static-libgcc', '-static-libstdc++'"
# The libmpv DLL is the only thing linked for real: -static puts libwinpthread in (libgcc and libstdc++ are static).
write_native "$work/native-mpv.ini" "'-static', '-static-libgcc'" "'-static', '-static-libgcc', '-static-libstdc++'"

# meson_pkg NAME SRC_DIR NATIVE_FILE [meson options...]
meson_pkg() {
  local name="$1" src="$2" native="$3"; shift 3
  rm -rf "${work:?}/$name-build"
  log "$name"
  run_logged "$name" bash -c 'set -e
    meson setup "$1" "$2" --native-file "$3" --prefix="$4" --libdir=lib --buildtype=release \
      --default-library=static --wrap-mode=nofallback "${@:6}"
    ninja -C "$1" -j"$5"
    ninja -C "$1" install' _ "$W/$name-build" "$(cygpath -m "$src")" "$(cygpath -m "$native")" "$P" "$jobs" "$@"
}

# cmake_pkg NAME SRC_DIR [cmake options...]: static libraries only, installed into the prefix.
cmake_pkg() {
  local name="$1" src="$2"; shift 2
  rm -rf "${work:?}/$name-build"
  log "$name"
  run_logged "$name" bash -c 'set -e
    cmake -S "$2" -B "$1" -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$3" \
      -DCMAKE_C_COMPILER=gcc -DCMAKE_CXX_COMPILER=g++ -DBUILD_SHARED_LIBS=OFF \
      -DCMAKE_POLICY_VERSION_MINIMUM=3.5 "${@:5}"
    cmake --build "$1" -j"$4"
    cmake --install "$1"' _ "$W/$name-build" "$(cygpath -m "$src")" "$P" "$jobs" "$@"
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

# --- Options -------------------------------------------------------------------------------------------------------
# Part of each package's stamp key: changing them rebuilds that package and the ones after it.
FRIBIDI_OPTS=(-Ddocs=false -Dbin=false -Dtests=false)
FREETYPE_OPTS=(-Dbrotli=disabled -Dbzip2=disabled -Dharfbuzz=disabled -Dpng=disabled -Dzlib=internal -Dtests=disabled)
HARFBUZZ_OPTS=(-Dglib=disabled -Dgobject=disabled -Dcairo=disabled -Dchafa=disabled -Dpng=disabled -Dzlib=disabled
  -Dicu=disabled -Dgraphite=disabled -Dgraphite2=disabled -Dfreetype=enabled -Dfontations=disabled -Dgdi=disabled
  -Ddirectwrite=disabled -Dcoretext=disabled -Dharfrust=disabled -Dkbts=disabled -Dwasm=disabled -Draster=disabled
  -Dvector=disabled -Dgpu=disabled -Dgpu_demo=disabled -Dsubset=disabled -Dtests=disabled -Dintrospection=disabled
  -Ddocs=disabled -Dutilities=disabled -Dbenchmark=disabled)
# Text rendering with DirectWrite (system fonts); there is no fontconfig on Windows.
LIBASS_OPTS=(-Dfontconfig=disabled -Ddirectwrite=enabled -Dcoretext=disabled -Dlibunibreak=disabled -Dasm=enabled
  -Drequire-system-font-provider=true -Dtest=disabled -Dcompare=disabled -Dprofile=disabled -Dfuzz=disabled
  -Dcheckasm=disabled)
DAV1D_OPTS=(-Denable_asm=true -Denable_tools=false -Denable_examples=false -Denable_tests=false -Denable_docs=false)
# ICC profiles for libplacebo and mpv (MIT). The GPL 3.0 plugins (fastfloat, threaded) stay off.
LCMS2_OPTS=(-Dtests=disabled -Djpeg=disabled -Dtiff=disabled -Dutils=false -Dfastfloat=false -Dthreaded=false
  -Dversionedlibs=false)
SPVCROSS_OPTS=(-DSPIRV_CROSS_SHARED=OFF -DSPIRV_CROSS_STATIC=ON -DSPIRV_CROSS_CLI=OFF -DSPIRV_CROSS_ENABLE_TESTS=OFF
  -DSPIRV_CROSS_ENABLE_GLSL=ON -DSPIRV_CROSS_ENABLE_HLSL=ON -DSPIRV_CROSS_ENABLE_MSL=OFF -DSPIRV_CROSS_ENABLE_CPP=OFF
  -DSPIRV_CROSS_ENABLE_REFLECT=ON -DSPIRV_CROSS_ENABLE_C_API=ON -DSPIRV_CROSS_ENABLE_UTIL=ON)
SHADERC_OPTS=(-DSHADERC_SKIP_TESTS=ON -DSHADERC_SKIP_EXAMPLES=ON -DSHADERC_SKIP_COPYRIGHT_CHECK=ON
  -DSHADERC_ENABLE_WERROR_COMPILE=OFF -DSPIRV_SKIP_TESTS=ON -DSPIRV_SKIP_EXECUTABLES=ON -DSPIRV_WERROR=OFF
  -DENABLE_GLSLANG_BINARIES=OFF -DGLSLANG_TESTS=OFF -DENABLE_CTEST=OFF)
# DASH manifests use FFmpeg's libxml2 demuxer. Keep the XML library static.
LIBXML2_OPTS=(-DLIBXML2_WITH_PROGRAMS=OFF -DLIBXML2_WITH_TESTS=OFF -DLIBXML2_WITH_ICONV=OFF
  -DLIBXML2_WITH_MODULES=OFF -DLIBXML2_WITH_THREADS=ON)
# Encoder libraries: static, library only. LAME without its frontend and MP3 decoder, and without its hardening flags
# (the stack protector would need libssp at link time). SVT-AV1 is the encoder alone, with its assembly (nasm).
LAME_OPTS=(--disable-shared --enable-static --disable-frontend --disable-decoder --disable-gtktest --disable-hardening)
OGG_OPTS=(-DBUILD_TESTING=OFF -DINSTALL_DOCS=OFF)
VORBIS_OPTS=(-DBUILD_TESTING=OFF)
OPUS_OPTS=(-Dtests=disabled -Dextra-programs=disabled -Ddocs=disabled)
SVTAV1_OPTS=(-DBUILD_APPS=OFF -DBUILD_TESTING=OFF -DSVT_AV1_LTO=OFF)
# The FFmpeg libraries libmpv and ffmpeg.exe share, installed as lib<name>.dll.a and <name>-<major>.dll.
FFMPEG_LIBS=(avcodec avformat avutil avfilter swscale swresample)
# FFmpeg as shared libraries (libmpv-2.dll and ffmpeg.exe use the same DLLs). Decoding: every LGPL decoder, demuxer,
# parser, bitstream filter and filter stays. Encoders and muxers only for what Lanterna needs: MJPEG and PNG (mpv
# screenshots and thumbnails); for file conversion MP3 (LAME), AAC, FLAC, ALAC, Opus, Vorbis, 16 and 24-bit PCM, AV1
# (SVT-AV1), GIF and MP4 subtitles, muxed to MP3, FLAC, M4A, Opus, OGG, WAV, AIFF, MKV, MOV, MP4, WebM, GIF and an
# image pipe; and for casting to a TV: AAC/AC-3 audio, subtitles (WebVTT, SRT) and hardware video
# (AMD AMF, NVIDIA NVENC, Windows Media Foundation; no x264, which is GPL), muxed to MPEG-TS, MP4, HLS, WebVTT, SRT
# and ADTS; 16 kHz PCM in WAV for speech recognition; IEC 61937 framing for audio passthrough.
# HTTP and HTTPS input, HLS and DASH demuxing, Windows SChannel for TLS. The pipe protocol
# carries ffmpeg.exe stdout for cast streams and subtitle extraction for casting and speech. No capture devices
# (libavdevice is off). D3D11VA, DXVA2 and D3D12VA give hardware decoding, dav1d AV1 in software, zlib compressed MKV
# tracks, libass the subtitles filter. ffmpeg.exe is the only program built. --disable-autodetect keeps the result
# the same whatever is installed in MSYS2. No iconv (mpv converts subtitle charsets itself), no bzip2/lzma.
FFMPEG_OPTS=(--disable-autodetect --disable-programs --enable-ffmpeg --disable-doc --disable-avdevice --enable-network --enable-schannel --enable-libxml2
  --disable-encoders --enable-encoder=mjpeg,png,aac,ac3,webvtt,srt,h264_amf,hevc_amf,h264_nvenc,hevc_nvenc,h264_mf,hevc_mf,pcm_s16le,libmp3lame,flac,alac,libopus,libvorbis,pcm_s24le,pcm_s16be,pcm_s24be,movtext,gif,libsvtav1
  --disable-muxers --enable-muxer=mpegts,mp4,hls,webvtt,srt,adts,wav,spdif,pcm_s16le,mp3,flac,ipod,opus,ogg,aiff,matroska,mov,webm,gif,image2pipe
  --disable-devices --disable-debug
  --disable-protocols --enable-protocol=file,pipe,data,http,https,httpproxy,tcp,tls,crypto
  --disable-pthreads --enable-w32threads --enable-zlib --disable-iconv --enable-libdav1d --enable-libass
  --enable-libmp3lame --enable-libopus --enable-libvorbis --enable-libsvtav1
  --enable-d3d11va --enable-dxva2 --enable-d3d12va --enable-amf --enable-ffnvcodec --enable-nvenc
  --enable-mediafoundation --enable-shared --disable-static)
# libplacebo: only the Direct3D 11 backend (what vo=gpu-next with gpu-api=d3d11 uses), shaders compiled with shaderc.
LIBPLACEBO_OPTS=(-Dd3d11=enabled -Dshaderc=enabled -Dglslang=disabled -Dopengl=disabled -Dvulkan=disabled
  -Dlcms=enabled -Dlibdovi=enabled -Dunwind=disabled -Dxxhash=disabled -Ddemos=false -Dtests=false)
# libmpv only, as the app uses it: vo=gpu-next on Direct3D 11 (gpu-api=d3d11, D3D11VA/DXVA2 interop), WASAPI audio,
# no scripting (Lua, JavaScript, C plugins), no youtube-dl, no optical discs, no OpenGL/ANGLE/Vulkan, no mpv window
# integrations (the app gives mpv a wid and has its own media keys and SMTC). -Dgpl=false keeps mpv itself LGPL.
MPV_OPTS=(--default-library=shared -Dprefer_static=true -Dgpl=false -Dlibmpv=true -Dcplayer=false -Dtests=false -Dfuzzers=false -Dbuild-date=false
  -Dlua=disabled -Djavascript=disabled -Dcplugins=disabled -Dlibarchive=disabled -Dlibbluray=disabled
  -Ddvdnav=disabled -Dcdda=disabled -Ddvbin=disabled -Ddvda=disabled -Drubberband=disabled -Duchardet=enabled
  -Dzimg=disabled -Dlcms2=enabled -Djpeg=disabled -Dlibcurl=disabled -Dlibavdevice=disabled -Dvapoursynth=disabled
  -Dsdl2-audio=disabled -Dsdl2-video=disabled -Dsdl2-gamepad=disabled -Dopenal=disabled -Djack=disabled
  -Dpipewire=disabled -Dpulse=disabled -Dsubrandr=disabled -Dvulkan=disabled -Dshaderc=enabled
  -Dspirv-cross=enabled -Dx11=disabled -Dwayland=disabled -Dgl=disabled -Degl=disabled -Degl-angle=disabled
  -Dgl-win32=disabled -Dgl-dxinterop=disabled -Dplain-gl=disabled -Dcaca=disabled -Dsixel=disabled
  -Dd3d11=enabled -Ddirect3d=disabled -Dd3d-hwaccel=enabled -Dd3d9-hwaccel=enabled -Dgl-dxinterop-d3d9=disabled
  -Dwasapi=enabled -Dwin32-smtc=disabled -Dvaapi-win32=disabled -Damf=disabled -Diconv=enabled -Dzlib=enabled
  -Dmanpage-build=disabled -Dhtml-build=disabled -Dpdf-build=disabled)

UCHARDET_OPTS=(-DBUILD_BINARY=OFF -DBUILD_SHARED_LIBS=OFF -DBUILD_STATIC=ON)
# GNU target matching the mingw toolchain; the Rust runtime is part of the static archive, panic=abort comes from
# the crate's own cargo-c settings.
LIBDOVI_TARGET=x86_64-pc-windows-gnu

# --- Packages, in build order --------------------------------------------------------------------------------------
build_zlib() {
  fetch_unpack ZLIB "$work/zlib"
  log zlib
  (cd "$work/zlib" && run_logged zlib bash -c './configure --static --prefix="$1" && make -j"$2" && make install' _ "$P" "$jobs")
}
# (OBJECTS_RES_yes=: the Windows version resource is only for the DLL, and windres cannot be run from here.)
build_libiconv() {
  fetch_unpack ICONV "$work/libiconv"
  log libiconv
  (cd "$work/libiconv" && run_logged libiconv bash -c './configure --prefix="$1" --host=x86_64-w64-mingw32 --disable-shared --enable-static --disable-nls && make -j"$2" OBJECTS_RES_yes= && make install OBJECTS_RES_yes=' _ "$P" "$jobs")
}
build_fribidi() { fetch_unpack FRIBIDI "$work/fribidi"; meson_pkg fribidi "$work/fribidi" "$work/native.ini" "${FRIBIDI_OPTS[@]}"; }
build_freetype() { fetch_unpack FREETYPE "$work/freetype"; meson_pkg freetype "$work/freetype" "$work/native.ini" "${FREETYPE_OPTS[@]}"; }
build_harfbuzz() { fetch_unpack HARFBUZZ "$work/harfbuzz"; meson_pkg harfbuzz "$work/harfbuzz" "$work/native.ini" "${HARFBUZZ_OPTS[@]}"; }
build_libass() { fetch_unpack LIBASS "$work/libass"; meson_pkg libass "$work/libass" "$work/native.ini" "${LIBASS_OPTS[@]}"; }
build_dav1d() { fetch_unpack DAV1D "$work/dav1d"; meson_pkg dav1d "$work/dav1d" "$work/native.ini" "${DAV1D_OPTS[@]}"; }
build_lcms2() { fetch_unpack LCMS2 "$work/lcms2"; meson_pkg lcms2 "$work/lcms2" "$work/native.ini" "${LCMS2_OPTS[@]}"; }
build_spirvcross() {
  fetch_unpack SPVCROSS "$work/spirv-cross"
  cmake_pkg spirv-cross "$work/spirv-cross" "${SPVCROSS_OPTS[@]}"
  # mpv and libplacebo look for the pkg-config name of the shared C library; these static ones have the same API.
  cat > "$prefix_u/lib/pkgconfig/spirv-cross-c-shared.pc" <<EOF
prefix=$P
libdir=\${prefix}/lib
includedir=\${prefix}/include/spirv_cross

Name: spirv-cross-c-shared
Description: C API for SPIRV-Cross (static libraries)
Version: 0.64.0
Libs: -L\${libdir} -lspirv-cross-c -lspirv-cross-glsl -lspirv-cross-hlsl -lspirv-cross-reflect -lspirv-cross-util -lspirv-cross-core -lstdc++
Cflags: -I\${includedir}
EOF
}
build_shaderc() {
  local src="$work/shaderc"
  fetch_unpack SHADERC "$src"
  fetch_unpack SC_GLSLANG "$src/third_party/glslang"
  fetch_unpack SC_SPVTOOLS "$src/third_party/spirv-tools"
  fetch_unpack SC_SPVHEADERS "$src/third_party/spirv-headers"
  cmake_pkg shaderc "$src" "${SHADERC_OPTS[@]}"
  # Only the static archives may be found by the linker: drop the shared libraries and tools shaderc installs.
  rm -f "$prefix_u"/bin/*.dll "$prefix_u"/bin/glslc.exe "$prefix_u"/lib/*.dll.a
  [ -f "$prefix_u/lib/libshaderc_combined.a" ] || fail "shaderc did not install libshaderc_combined.a"
  # libshaderc_combined.a holds shaderc, glslang and SPIRV-Tools in one archive.
  cat > "$prefix_u/lib/pkgconfig/shaderc.pc" <<EOF
prefix=$P
libdir=\${prefix}/lib
includedir=\${prefix}/include

Name: shaderc
Description: GLSL to SPIR-V compilation (static, combined)
Version: 2026.5
Libs: -L\${libdir} -lshaderc_combined -lstdc++
Cflags: -I\${includedir}
EOF
}
build_amf_headers() {
  local src="$work/amf-headers"
  fetch_unpack AMF "$src"
  rm -rf "${prefix_u:?}/include/AMF"
  cp -r "$src/AMF" "$prefix_u/include/AMF"
  [ -f "$prefix_u/include/AMF/core/Version.h" ] || fail "AMF headers were not installed"
}
build_ffnvcodec() {
  local src="$work/nv-codec-headers"
  fetch_unpack FFNVCODEC "$src"
  log nv-codec-headers
  run_logged nv-codec-headers make -C "$src" install PREFIX="$P"
  [ -f "$prefix_u/lib/pkgconfig/ffnvcodec.pc" ] || fail "ffnvcodec.pc was not installed"
}
build_libxml2() {
  fetch_unpack LIBXML2 "$work/libxml2"
  cmake_pkg libxml2 "$work/libxml2" "${LIBXML2_OPTS[@]}"
}
build_lame() {
  fetch_unpack LAME "$work/lame"
  log lame
  (cd "$work/lame" && run_logged lame bash -c 'set -e
    ./configure --prefix="$1" --host=x86_64-w64-mingw32 "${@:3}"
    make -j"$2"
    make install' _ "$P" "$jobs" "${LAME_OPTS[@]}")
}
build_ogg() { fetch_unpack OGG "$work/libogg"; cmake_pkg libogg "$work/libogg" "${OGG_OPTS[@]}"; }
# (CMAKE_PREFIX_PATH: our libogg, not one installed in MSYS2.)
build_vorbis() {
  fetch_unpack VORBIS "$work/libvorbis"
  cmake_pkg libvorbis "$work/libvorbis" "${VORBIS_OPTS[@]}" -DCMAKE_PREFIX_PATH="$P"
}
build_opus() { fetch_unpack OPUS "$work/opus"; meson_pkg opus "$work/opus" "$work/native.ini" "${OPUS_OPTS[@]}"; }
build_svtav1() { fetch_unpack SVTAV1 "$work/svt-av1"; cmake_pkg svt-av1 "$work/svt-av1" "${SVTAV1_OPTS[@]}"; }
build_ffmpeg() {
  local src="$work/ffmpeg" build="$work/ffmpeg-build" rt="$prefix_u/ffmpeg-rt" lib
  fetch_unpack FFMPEG "$src"
  rm -rf "${build:?}" "${rt:?}"; mkdir -p "$build" "$rt"
  # (--use-temp-file: windres' default of piping the preprocessor fails when there is no console, as in CI.)
  # The FFmpeg DLLs must not need libstdc++-6.dll or libwinpthread-1.dll (libass pulls in HarfBuzz, which is C++,
  # and gcc adds -lpthread to every link): a directory searched first holds the static archives under those names.
  for lib in libstdc++.a libwinpthread.a libpthread.a; do
    cp "$(gcc -print-file-name=$lib)" "$rt/$lib"
  done
  log ffmpeg
  (cd "$build" && run_logged ffmpeg bash -c 'set -e
    "$1/configure" --prefix="$2" --cc=gcc --cxx=g++ --pkg-config=pkgconf --pkg-config-flags=--static \
      --x86asmexe=nasm --windres="windres --use-temp-file" --extra-cflags="-I$2/include" --extra-ldflags="-L$4 -L$2/lib -static-libgcc" "${@:5}"
    make -j"$3"
    make install' _ "$(cygpath -m "$src")" "$P" "$jobs" "$(cygpath -m "$rt")" "${FFMPEG_OPTS[@]}")
  # The licence FFmpeg's configure settled on, from its own summary: must be LGPL.
  grep -q "^License: LGPL version 2.1 or later" "$work/ffmpeg.log" \
    || fail "ffmpeg is not LGPL 2.1+: $(grep '^License:' "$work/ffmpeg.log")"
  for lib in "${FFMPEG_LIBS[@]}"; do
    [ -f "$prefix_u/lib/lib$lib.dll.a" ] || fail "ffmpeg did not install lib$lib.dll.a"
    # libmpv-2.dll is linked with -static, which only looks at lib*.a: the import library is a normal archive.
    cp "$prefix_u/lib/lib$lib.dll.a" "$prefix_u/lib/lib$lib.a"
  done
  [ -f "$prefix_u/bin/ffmpeg.exe" ] || fail "ffmpeg.exe was not built"
  # The DLLs and the program go to their own folder: later packages remove the DLLs in bin/ (they need static libs).
  rm -rf "${prefix_u:?}/ffmpeg-out"; mkdir -p "$prefix_u/ffmpeg-out"
  for lib in "${FFMPEG_LIBS[@]}"; do
    set -- "$prefix_u/bin/$lib"-[0-9]*.dll
    [ -f "$1" ] && [ $# -eq 1 ] || fail "expected exactly one $lib DLL in $prefix_u/bin"
    cp "$1" "$prefix_u/ffmpeg-out/"
  done
  cp "$prefix_u/bin/ffmpeg.exe" "$prefix_u/ffmpeg-out/"
}
build_uchardet() {
  fetch_unpack UCHARDET "$work/uchardet"
  cmake_pkg uchardet "$work/uchardet" "${UCHARDET_OPTS[@]}"
  rm -f "$prefix_u"/bin/*.dll "$prefix_u"/lib/*.dll.a
}
build_libdovi() {
  fetch_unpack LIBDOVI "$work/libdovi"
  rustup target add "$LIBDOVI_TARGET" >/dev/null 2>&1 || true
  log libdovi
  (cd "$work/libdovi/dolby_vision" && run_logged libdovi bash -c 'set -e
    cargo cinstall --locked --release --features capi --library-type staticlib --target "$3" \
      --target-dir "$4" --prefix "$1" --libdir "$1/lib" --includedir "$1/include" --pkgconfigdir "$1/lib/pkgconfig"
    ' _ "$P" "$jobs" "$LIBDOVI_TARGET" "$W/libdovi-target")
  [ -f "$prefix_u/lib/libdovi.a" ] || fail "libdovi.a was not installed"
}
build_libplacebo() {
  local src="$work/libplacebo" sub
  fetch_unpack LIBPLACEBO "$src"
  for sub in PL_FAST_FLOAT PL_VULKAN_HEADERS; do
    local -n spec_ref="$sub"
    a="$(fetch "${spec_ref[@]}")"
    unpack "$a" "$src/3rdparty/${spec_ref[0]}"
  done
  meson_pkg libplacebo "$src" "$work/native.ini" "${LIBPLACEBO_OPTS[@]}"
}
build_mpv() {
  fetch_unpack MPV "$work/mpv"
  meson_pkg mpv "$work/mpv" "$work/native-mpv.ini" "${MPV_OPTS[@]}"
}

steps=(zlib libiconv fribidi freetype harfbuzz libass dav1d lcms2 spirvcross shaderc amf_headers ffnvcodec libxml2 lame ogg vorbis opus svtav1 ffmpeg uchardet libdovi libplacebo mpv)
key_of() {
  case "$1" in
    zlib) echo "${ZLIB[1]}" ;;
    libiconv) echo "${ICONV[1]}" ;;
    fribidi) echo "${FRIBIDI[1]} ${FRIBIDI_OPTS[*]}" ;;
    freetype) echo "${FREETYPE[1]} ${FREETYPE_OPTS[*]}" ;;
    harfbuzz) echo "${HARFBUZZ[1]} ${HARFBUZZ_OPTS[*]}" ;;
    libass) echo "${LIBASS[1]} ${LIBASS_OPTS[*]}" ;;
    dav1d) echo "${DAV1D[1]} ${DAV1D_OPTS[*]}" ;;
    lcms2) echo "${LCMS2[1]} ${LCMS2_OPTS[*]}" ;;
    spirvcross) echo "${SPVCROSS[1]} ${SPVCROSS_OPTS[*]}" ;;
    shaderc) echo "${SHADERC[1]} ${SC_GLSLANG[1]} ${SC_SPVTOOLS[1]} ${SC_SPVHEADERS[1]} ${SHADERC_OPTS[*]}" ;;
    amf_headers) echo "${AMF[1]}" ;;
    ffnvcodec) echo "${FFNVCODEC[1]}" ;;
    libxml2) echo "${LIBXML2[1]} ${LIBXML2_OPTS[*]}" ;;
    lame) echo "${LAME[1]} ${LAME_OPTS[*]}" ;;
    ogg) echo "${OGG[1]} ${OGG_OPTS[*]}" ;;
    vorbis) echo "${VORBIS[1]} ${VORBIS_OPTS[*]}" ;;
    opus) echo "${OPUS[1]} ${OPUS_OPTS[*]}" ;;
    svtav1) echo "${SVTAV1[1]} ${SVTAV1_OPTS[*]}" ;;
    ffmpeg) echo "${FFMPEG[1]} ${FFMPEG_OPTS[*]}" ;;
    uchardet) echo "${UCHARDET[1]} ${UCHARDET_OPTS[*]}" ;;
    libdovi) echo "${LIBDOVI[1]} $LIBDOVI_TARGET $CARGO_C_VERSION" ;;
    libplacebo) echo "${LIBPLACEBO[1]} ${PL_FAST_FLOAT[1]} ${PL_VULKAN_HEADERS[1]} ${LIBPLACEBO_OPTS[*]}" ;;
    mpv) echo "${MPV[1]} ${MPV_OPTS[*]}" ;;
  esac
}

# A package is rebuilt when its stamp (version + flags + compiler) differs or a package before it was rebuilt.
# cargo-c (builds the C API of Rust crates), installed into the cache; not part of the rebuild chain.
if [ ! -f "$stamps/cargo-c" ] || [ "$(cat "$stamps/cargo-c")" != "$CARGO_C_VERSION" ]; then
  log "install cargo-c $CARGO_C_VERSION (a few minutes)"
  run_logged cargo-c cargo install cargo-c --version "$CARGO_C_VERSION" --locked --root "$(cygpath -m "$cache/tools")"
  echo "$CARGO_C_VERSION" > "$stamps/cargo-c"
fi
CC_ID="$(gcc -dumpfullversion) $(gcc -dumpmachine)"
start=$(date +%s)
rebuilt=no
for s in "${steps[@]}"; do
  key="$(key_of "$s") | $CC_ID"
  if [ "$rebuilt" = no ] && [ -f "$stamps/$s" ] && [ "$(cat "$stamps/$s")" = "$key" ]; then continue; fi
  rebuilt=yes
  rm -f "$stamps/$s"
  "build_$s"
  echo "$key" > "$stamps/$s"
done

# --- Output --------------------------------------------------------------------------------------------------------
if [ "$rebuilt" = yes ] || [ ! -f "$out/libmpv-2.dll" ]; then
  log "collect the output"
  mpv_build="$work/mpv-build"
  dll="$(find "$mpv_build" -maxdepth 1 -name 'libmpv*.dll' | head -1)"
  [ -n "$dll" ] || fail "no libmpv DLL in $mpv_build"
  rm -rf "${out:?}"; mkdir -p "$out/include/mpv" "$out/licenses"
  cp "$dll" "$out/libmpv-2.dll"
  strip --strip-unneeded "$out/libmpv-2.dll"
  # FFmpeg's shared libraries and the ffmpeg program (same folder as libmpv-2.dll when installed).
  cp "$prefix_u"/ffmpeg-out/*.dll "$prefix_u/ffmpeg-out/ffmpeg.exe" "$out/"
  strip --strip-unneeded "$out"/av*.dll "$out"/sw*.dll "$out/ffmpeg.exe"
  imp="$(find "$mpv_build" -maxdepth 1 -name 'libmpv*.dll.a' | head -1)"
  [ -n "$imp" ] && cp "$imp" "$out/libmpv.dll.a"
  cp "$work"/mpv/include/mpv/*.h "$out/include/mpv/"

  # Licence texts of everything inside the DLL.
  lic() { # SRC_FILE DEST_NAME
    [ -f "$1" ] || fail "licence file missing: $1"
    cp "$1" "$out/licenses/$2"
  }
  lic "$work/mpv/LICENSE.LGPL" mpv-LICENSE.LGPL
  lic "$work/mpv/Copyright" mpv-Copyright
  lic "$work/ffmpeg/COPYING.LGPLv2.1" ffmpeg-COPYING.LGPLv2.1
  lic "$work/ffmpeg/LICENSE.md" ffmpeg-LICENSE.md
  lic "$work/libxml2/Copyright" libxml2-Copyright
  lic "$work/lame/COPYING" lame-COPYING
  lic "$work/lame/LICENSE" lame-LICENSE
  lic "$work/libogg/COPYING" libogg-COPYING
  lic "$work/libvorbis/COPYING" libvorbis-COPYING
  lic "$work/opus/COPYING" opus-COPYING
  lic "$work/svt-av1/LICENSE.md" SVT-AV1-LICENSE.md
  lic "$work/svt-av1/LICENSE-BSD2.md" SVT-AV1-LICENSE-BSD2.md
  lic "$work/svt-av1/PATENTS.md" SVT-AV1-PATENTS.md
  lic "$work/svt-av1/third_party/fastfeat/LICENSE" SVT-AV1-fastfeat-LICENSE
  svtav1_notices "$work/svt-av1" "$out/licenses/SVT-AV1-NOTICES.txt" \
    || fail "the notices of SVT-AV1's third-party code are incomplete"
  lic "$work/libplacebo/LICENSE" libplacebo-LICENSE
  lic "$work/libass/COPYING" libass-COPYING
  lic "$work/freetype/LICENSE.TXT" freetype-LICENSE.TXT
  lic "$work/freetype/docs/FTL.TXT" freetype-FTL.TXT
  lic "$work/harfbuzz/COPYING" harfbuzz-COPYING
  lic "$work/fribidi/COPYING" fribidi-COPYING
  lic "$work/dav1d/COPYING" dav1d-COPYING
  lic "$work/lcms2/LICENSE" lcms2-LICENSE
  lic "$work/libiconv/COPYING.LIB" libiconv-COPYING.LIB
  lic "$work/spirv-cross/LICENSE" SPIRV-Cross-LICENSE
  lic "$work/shaderc/LICENSE" shaderc-LICENSE
  lic "$work/shaderc/third_party/glslang/LICENSE.txt" glslang-LICENSE.txt
  lic "$work/shaderc/third_party/spirv-tools/LICENSE" SPIRV-Tools-LICENSE
  lic "$work/shaderc/third_party/spirv-headers/LICENSE" SPIRV-Headers-LICENSE
  lic "$work/uchardet/COPYING" uchardet-COPYING
  lic "$work/libdovi/LICENSE" libdovi-LICENSE
  lic "$work/libplacebo/3rdparty/fast_float/LICENSE-MIT" fast_float-LICENSE-MIT
  lic "$work/libplacebo/3rdparty/fast_float/LICENSE-APACHE" fast_float-LICENSE-APACHE
  lic "$work/libplacebo/3rdparty/Vulkan-Headers/LICENSE.md" Vulkan-Headers-LICENSE.md
  lic "$work/libplacebo/3rdparty/Vulkan-Headers/LICENSES/Apache-2.0.txt" Vulkan-Headers-LICENSE-Apache-2.0.txt
  # The AMF and ffnvcodec headers carry their MIT licence as the comment at the top of each header (no licence file).
  sed -n '1,/^\/\*\*$/{/^\/\*\*$/!p}' "$work/amf-headers/AMF/core/Version.h" | sed 's|^// \?||' > "$out/licenses/AMF-LICENSE"
  sed -n '1,/^ \*\/$/p' "$work/nv-codec-headers/include/ffnvcodec/nvEncodeAPI.h" | sed -e '1d;$d' -e 's|^ \* \?||' > "$out/licenses/ffnvcodec-LICENSE"
  grep -q "MIT license" "$out/licenses/AMF-LICENSE" && grep -q "Permission is hereby granted" "$out/licenses/ffnvcodec-LICENSE" \
    || fail "licence text of the AMF or ffnvcodec headers not found"
  # zlib's licence is the notice at the end of its README.
  sed -n '/^Copyright notice:/,$p' "$work/zlib/README" > "$out/licenses/zlib-LICENSE"
  # The toolchain's runtime that is linked in statically: GPL-3.0 with the GCC Runtime Library Exception
  # (libgcc, libstdc++), mingw-w64 CRT (ZPL/public domain) and winpthreads (MIT).
  # MSYS2 has moved these texts between packages: the first path that exists wins, the name in licenses/ stays.
  runtime_lic() { # DEST_NAME CANDIDATE...
    local name="$1" f; shift
    for f in "$@"; do [ -f "$f" ] && { lic "$f" "$name"; return; }; done
    fail "licence file missing: $*"
  }
  L=/ucrt64/share/licenses
  runtime_lic runtime-RUNTIME.LIBRARY.EXCEPTION "$L/gcc-libs/RUNTIME.LIBRARY.EXCEPTION" "$L/libgcc/COPYING.RUNTIME"
  runtime_lic runtime-COPYING.MinGW-w64-runtime.txt "$L/mingw-w64/COPYING.MinGW-w64-runtime.txt" \
    "$L/crt/COPYING.MinGW-w64-runtime.txt"
  runtime_lic runtime-COPYING "$L/winpthreads/COPYING"
  cat > "$out/licenses/README.txt" <<EOF
libmpv-2.dll, the FFmpeg DLLs (avcodec, avformat, avutil, avfilter, swscale, swresample) and ffmpeg.exe for Lanterna
(Windows x64), built by libmpv/build-libmpv.sh from unmodified source releases (official URLs below, SHA-256
checked by the script). FFmpeg and its dependencies are in separate DLLs used by libmpv-2.dll and ffmpeg.exe.
You can replace FFmpeg with your own build (same major version, or relink libmpv).
Everything depends only on Windows system DLLs and on each other. The set is LGPL-2.1-or-later as a whole: you may
replace any library with your own build by re-running the script with a modified source archive (the exact flags are
in the script) and relinking.

How to rebuild: MSYS2 (UCRT64 shell) with  pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,binutils,meson,ninja,
nasm,pkgconf,cmake,python} make curl tar patch diffutils xz bzip2  then  libmpv/build-libmpv.sh [--jobs N]
(output: %LOCALAPPDATA%\\lanterna-deps\\out). Libraries come only from the sources below, never from MSYS2.

Component (licence)                                      Source
mpv ${MPV[1]} (LGPL-2.1-or-later, -Dgpl=false)           ${MPV[2]}
FFmpeg ${FFMPEG[1]} (LGPL-2.1-or-later, no GPL/nonfree; shared DLLs + ffmpeg.exe)  ${FFMPEG[2]}
libxml2 ${LIBXML2[1]} (MIT, static inside FFmpeg)       ${LIBXML2[2]}
LAME ${LAME[1]} (LGPL-2.0-or-later, static inside FFmpeg)  ${LAME[2]}
libogg ${OGG[1]} (BSD-3-Clause, static inside FFmpeg)     ${OGG[2]}
libvorbis ${VORBIS[1]} (BSD-3-Clause, static inside FFmpeg)  ${VORBIS[2]}
Opus ${OPUS[1]} (BSD-3-Clause, static inside FFmpeg)      ${OPUS[2]}
SVT-AV1 ${SVTAV1[1]} (BSD-3-Clause-Clear and AOM Patent License 1.0, static inside FFmpeg)  ${SVTAV1[2]}
AMF headers ${AMF[1]} (MIT, headers only)                ${AMF[2]}
nv-codec-headers ${FFNVCODEC[1]} (MIT, headers only)     ${FFNVCODEC[2]}
libplacebo ${LIBPLACEBO[1]} (LGPL-2.1-or-later)          ${LIBPLACEBO[2]}
FriBidi ${FRIBIDI[1]} (LGPL-2.1-or-later)                ${FRIBIDI[2]}
GNU libiconv ${ICONV[1]} (LGPL-2.1-or-later)             ${ICONV[2]}
libass ${LIBASS[1]} (ISC)                                ${LIBASS[2]}
HarfBuzz ${HARFBUZZ[1]} (MIT)                            ${HARFBUZZ[2]}
FreeType ${FREETYPE[1]} (FreeType License)               ${FREETYPE[2]}
dav1d ${DAV1D[1]} (BSD-2-Clause)                         ${DAV1D[2]}
Little CMS ${LCMS2[1]} (MIT)                             ${LCMS2[2]}
zlib ${ZLIB[1]} (zlib licence)                           ${ZLIB[2]}
shaderc ${SHADERC[1]} (Apache-2.0)                       ${SHADERC[2]}
  glslang ${SC_GLSLANG[1]} (BSD-3-Clause, Apache-2.0, MIT parts)  ${SC_GLSLANG[2]}
  SPIRV-Tools ${SC_SPVTOOLS[1]} (Apache-2.0)             ${SC_SPVTOOLS[2]}
  SPIRV-Headers ${SC_SPVHEADERS[1]} (MIT)                ${SC_SPVHEADERS[2]}
SPIRV-Cross ${SPVCROSS[1]} (Apache-2.0)                  ${SPVCROSS[2]}
uchardet ${UCHARDET[1]} (MPL-1.1 / GPL-2.0+ / LGPL-2.1+, used under LGPL-2.1+)  ${UCHARDET[2]}
libdovi ${LIBDOVI[1]} (MIT; Rust crates dolby_vision, bitvec, serde, ... MIT/Apache-2.0, Rust std MIT/Apache-2.0)  ${LIBDOVI[2]}
fast_float ${PL_FAST_FLOAT[1]} (MIT/Apache-2.0)          ${PL_FAST_FLOAT[2]}
Vulkan-Headers ${PL_VULKAN_HEADERS[1]} (Apache-2.0, headers only)  ${PL_VULKAN_HEADERS[2]}
mingw-w64 CRT, winpthreads (MIT/ZPL), libgcc and libstdc++ (GPL-3.0 with the GCC Runtime Library Exception): the
MSYS2 UCRT64 toolchain's runtime, linked statically.

Source archives:
$(for v in MPV FFMPEG LIBXML2 LAME OGG VORBIS OPUS SVTAV1 AMF FFNVCODEC LIBPLACEBO UCHARDET LIBDOVI FRIBIDI ICONV LIBASS HARFBUZZ FREETYPE DAV1D LCMS2 ZLIB SHADERC SC_GLSLANG SC_SPVTOOLS SC_SPVHEADERS SPVCROSS PL_FAST_FLOAT PL_VULKAN_HEADERS; do
  declare -n a="$v"; echo "  ${a[2]}"; done)

Lanterna project: https://github.com/Franz-89/lanterna-player   Website: https://lanternaplayer.com/

Corresponding source code: the archives above, the build script and the rebuild steps are also published as one
libmpv-sources package matching the service build at
  https://github.com/Franz-89/lanterna-player/releases
Written offer: for at least three years from the release of this version of Lanterna, you may ask for the
corresponding source code of the LGPL components above, on any physical medium customarily used for software
interchange, for a charge no more than the cost of performing that distribution, by opening an issue at
  https://github.com/Franz-89/lanterna-player/issues

Portions of this software are copyright (C) The FreeType Project (www.freetype.org). All rights reserved.

FFmpeg configuration: ${FFMPEG_OPTS[*]}
libxml2: ${LIBXML2_OPTS[*]}
LAME: ${LAME_OPTS[*]}
libogg: ${OGG_OPTS[*]}
libvorbis: ${VORBIS_OPTS[*]}
Opus: ${OPUS_OPTS[*]}
SVT-AV1: ${SVTAV1_OPTS[*]}
libplacebo: ${LIBPLACEBO_OPTS[*]}
mpv: ${MPV_OPTS[*]}
EOF
fi

# --- Checks on the DLL ---------------------------------------------------------------------------------------------
dll="$out/libmpv-2.dll"
log "check $dll"
# Only Windows system DLLs and our own FFmpeg DLLs may be imported (by libmpv, the FFmpeg DLLs and ffmpeg.exe).
for f in "$dll" "$out"/av*.dll "$out"/sw*.dll "$out/ffmpeg.exe"; do
  bad="$(objdump -p "$f" | sed -n 's/^\s*DLL Name: //p' | tr 'A-Z' 'a-z' \
    | grep -v -E '^(kernel32|user32|gdi32|advapi32|shell32|ole32|oleaut32|ws2_32|winmm|bcrypt|crypt32|dxgi|d3d11|d3d9|d3d12|d3dcompiler_47|dwmapi|imm32|version|shlwapi|setupapi|uuid|avrt|mfplat|mf|mfreadwrite|propsys|shcore|userenv|bcryptprimitives|comdlg32|comctl32|rpcrt4|secur32|ncrypt|ntdll|msvcrt|ucrtbase|usp10|uxtheme|winspool\.drv|dcomp|dwrite|d2d1|windowscodecs|avifil32|msacm32|iphlpapi|winhttp|api-ms-win-[a-z0-9-]+)\.(dll|drv)$' \
    | grep -v -E "^($(IFS='|'; echo "${FFMPEG_LIBS[*]}"))-[0-9]+\\.dll\$" || true)"
  [ -z "$bad" ] || fail "$(basename "$f") imports non-system libraries: $bad"
done
# ffmpeg.exe: LGPL only, the wanted encoders and muxers present, no GPL encoder.
ffv="$("$out/ffmpeg.exe" -hide_banner -version)"
case "$ffv" in *--enable-gpl*|*--enable-nonfree*|*--enable-version3*) fail "ffmpeg.exe is not plain LGPL: $ffv" ;; esac
ffenc="$("$out/ffmpeg.exe" -hide_banner -encoders)"
for e in aac ac3 webvtt srt h264_amf hevc_amf h264_nvenc hevc_nvenc h264_mf hevc_mf mjpeg png pcm_s16le \
  libmp3lame flac alac libopus libvorbis pcm_s24le pcm_s16be pcm_s24be mov_text gif libsvtav1; do
  echo "$ffenc" | grep -qE "^ [A-Z.]+ $e " || fail "ffmpeg.exe has no $e encoder"
done
! echo "$ffenc" | grep -qE ' (libx264|libx265|libfdk_aac) ' || fail "ffmpeg.exe lists a GPL/nonfree encoder"
ffmux="$("$out/ffmpeg.exe" -hide_banner -muxers)"
for m in mpegts mp4 hls webvtt srt adts wav spdif s16le mp3 flac ipod opus ogg aiff matroska mov webm gif image2pipe; do
  echo "$ffmux" | grep -qE "^ [D ]E +$m " || fail "ffmpeg.exe has no $m muxer"
done
ffprotocols="$("$out/ffmpeg.exe" -hide_banner -protocols)"
for p in http https pipe; do
  echo "$ffprotocols" | grep -qE "^ +$p$" || fail "ffmpeg.exe has no $p protocol"
done
ffdemux="$("$out/ffmpeg.exe" -hide_banner -demuxers)"
for m in dash hls; do
  echo "$ffdemux" | grep -qE "^ [D ]+ +$m " || fail "ffmpeg.exe has no $m demuxer"
done
PYTHONUTF8=1 python - "$(cygpath -m "$dll")" <<'EOF'
import ctypes, os, sys
dll = sys.argv[1]
os.add_dll_directory(os.path.dirname(dll))
lib = ctypes.CDLL(dll)  # the FFmpeg DLLs next to it are found through add_dll_directory
lib.mpv_create.restype = ctypes.c_void_p
lib.mpv_get_property_string.restype = ctypes.c_char_p
lib.mpv_get_property_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
lib.mpv_set_option_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
lib.mpv_initialize.argtypes = [ctypes.c_void_p]
h = lib.mpv_create()
for k, v in ((b"vo", b"null"), (b"ao", b"null")):
    lib.mpv_set_option_string(h, k, v)
assert lib.mpv_initialize(h) == 0, "mpv_initialize failed"
get = lambda n: (lib.mpv_get_property_string(h, n) or b"").decode()
conf = get(b"mpv-configuration")
print("mpv", get(b"mpv-version"), "|", get(b"ffmpeg-version"))
print("configuration:", conf[:300])
assert "-Dgpl=false" in conf, "mpv-configuration does not show -Dgpl=false"
EOF
size=$(stat -c %s "$dll")
log "done in $(( $(date +%s) - start )) s: $dll ($(( size / 1048576 )) MB)"
