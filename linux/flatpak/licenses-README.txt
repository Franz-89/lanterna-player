libmpv for Lanterna (Flatpak), built by flatpak-builder from unmodified source releases (official URLs below,
SHA-256 or commit checked by the manifest linux/flatpak/io.github.franz_89.lanterna-player.yml). Each library is a shared
library in /app/lib of the Flatpak; mpv is built with -Dgpl=false and FFmpeg without --enable-gpl and
--enable-nonfree, so the set is LGPL-2.1-or-later as a whole. You may replace any of them with your own build:
change the module in the manifest and rebuild, or put your own libmpv.so.2 first in LD_LIBRARY_PATH.

The other libraries (GTK, libadwaita, GLib, HarfBuzz, FreeType, FriBidi, fontconfig, dav1d, libogg, libvorbis,
Opus, libva, libdrm, Mesa, PipeWire, PulseAudio, glibc) are part of the GNOME 51 Flatpak runtime (org.gnome.Platform), which ships its own
licence texts in /usr/share/licenses inside the runtime. The Rust crates linked into the lanterna executable
(gtk4, libadwaita, glib, toml, libc and their dependencies, listed in linux/Cargo.lock) have their copyright
notices and licence texts in THIRD-PARTY-RUST.txt, next to THIRD-PARTY-NOTICES.txt. Lanterna's own licence
(GPL-3.0-or-later) is the file LICENSE in /app/share/licenses/io.github.franz_89.lanterna-player/.

Component (licence)                                      Source
mpv 0.42.0 (LGPL-2.1-or-later, -Dgpl=false)              https://github.com/mpv-player/mpv/archive/v0.42.0.tar.gz
FFmpeg 9.1 (LGPL-2.1-or-later, no GPL/nonfree)           https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
LAME 4.1 (LGPL-2.0-or-later, MP3 encoder)                https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz
SVT-AV1 4.3.0 (BSD-3-Clause-Clear and AOM Patent License 1.0)  https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v4.3.0/SVT-AV1-v4.3.0.tar.bz2
libplacebo 7.387.0 (LGPL-2.1-or-later)                   https://github.com/haasn/libplacebo/tree/v7.387.0
libass 0.17.5 (ISC)                                      https://github.com/libass/libass/releases/download/0.17.5/libass-0.17.5.tar.xz
uchardet 0.0.8 (MPL-1.1 / GPL-2.0+ / LGPL-2.1+, used under LGPL-2.1+)  https://www.freedesktop.org/software/uchardet/releases/uchardet-0.0.8.tar.xz
fast_float (MIT/Apache-2.0, part of libplacebo)          https://github.com/fastfloat/fast_float
libdisplay-info 0.4.0 (MIT)                              https://gitlab.freedesktop.org/emersion/libdisplay-info/-/releases/0.4.0/downloads/libdisplay-info-0.4.0.tar.xz
whisper.cpp 1.9.6 (MIT, separate program whisper-server)   https://github.com/ggml-org/whisper.cpp/tree/v1.9.6

Files in this folder: mpv-LICENSE.LGPL, mpv-Copyright, FFmpeg-COPYING.LGPLv2.1, FFmpeg-LICENSE.md,
lame-COPYING, lame-LICENSE, SVT-AV1-LICENSE.md, SVT-AV1-LICENSE-BSD2.md, SVT-AV1-PATENTS.md,
SVT-AV1-fastfeat-LICENSE, libplacebo-LICENSE, fast_float-LICENSE-MIT, fast_float-LICENSE-APACHE, libass-COPYING, uchardet-COPYING, libdisplay-info-LICENSE,
whisper.cpp-LICENSE, Material-Symbols-Apache-2.0.txt (the icons Lanterna draws).

FFmpeg configuration: --enable-shared --disable-static --disable-programs --enable-ffmpeg --disable-doc
--disable-debug --enable-network --enable-gnutls --enable-libxml2 --disable-protocols
--enable-protocol=file,pipe,subfile,data,http,https,httpproxy,tcp,tls,crypto --disable-avdevice --disable-devices --disable-encoders
--enable-encoder=png,mjpeg,aac,ac3,srt,h264_vaapi,hevc_vaapi,pcm_s16le,libmp3lame,flac,alac,libopus,libvorbis,pcm_s24le,pcm_s16be,pcm_s24be,movtext,gif,libsvtav1,webvtt
--disable-muxers --enable-muxer=mpegts,adts,srt,wav,spdif,mp3,flac,ipod,opus,ogg,aiff,matroska,mov,webm,gif,image2pipe,webvtt,mp4
--enable-libmp3lame --enable-libopus --enable-libvorbis --enable-libsvtav1 --extra-cflags=-I/app/include
--enable-libass --enable-libdav1d --enable-vaapi --enable-libdrm --enable-vulkan. The ffmpeg program
(/app/bin/ffmpeg, same licence) prepares the stream when Lanterna casts a video to a TV and converts files.
Playing http and https addresses uses the GNOME runtime's GnuTLS (LGPL-2.1-or-later) and, for DASH, its libxml2 (MIT);
neither is copied into this package.
mpv: -Dgpl=false -Dlibmpv=true -Dcplayer=false, no Lua/JavaScript, discs or capture inputs (full list in the
manifest).
