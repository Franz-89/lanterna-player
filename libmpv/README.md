# libmpv for Lanterna on Windows

Lanterna for Windows ships `libmpv-2.dll`, an LGPL build of [mpv](https://mpv.io/) with the libraries listed in [COMPONENTS.txt](COMPONENTS.txt), FFmpeg as shared DLLs (`avcodec-N.dll`, `avformat-N.dll`, `avutil-N.dll`, `avfilter-N.dll`, `swscale-N.dll`, `swresample-N.dll`) that libmpv uses, and `ffmpeg.exe`. This folder holds what you need to rebuild it, as the LGPL requires:

- [build-libmpv.sh](build-libmpv.sh): the script that builds the DLL from the unmodified source release archives (pinned versions, SHA-256 checked, exact build flags).
- [COMPONENTS.txt](COMPONENTS.txt): every component with its version, licence and source URL, plus the rebuild steps.

Address playback requires a build with the HTTP and HTTPS protocols and the HLS and DASH demuxers. The recipe uses Windows SChannel for HTTPS and static libxml2 for DASH. The FFmpeg S/PDIF muxer supplies bitstream framing for audio passthrough. The recipe checks these capabilities before staging the build.

`ffmpeg.exe` uses `pipe:1` for cast streams and subtitle extraction for casting and speech. The build omits `subfile` because Lanterna uses no byte-range input protocol for local files. Address playback only allows HTTP, HTTPS, TCP, TLS and the FFmpeg crypto wrapper for encrypted HLS.

File conversion uses `ffmpeg.exe` with the encoders for MP3 (LAME), AAC, FLAC, ALAC, Opus, Vorbis, 16 and 24-bit PCM, AV1 (SVT-AV1, assembled with nasm), GIF and MP4 subtitles, and the muxers for MP3, FLAC, M4A, Opus, OGG, WAV, AIFF, MKV, MOV, MP4, WebM, GIF and an image pipe. LAME, libogg, libvorbis, Opus and SVT-AV1 are static libraries inside `avcodec`, so the set of DLLs does not depend on them. The recipe checks that every encoder and muxer is present.

## Rebuild

1. Install [MSYS2](https://www.msys2.org) and open the **UCRT64** shell.
2. Install the build tools: `pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,binutils,meson,ninja,nasm,pkgconf,cmake,python} make curl tar patch diffutils xz bzip2`.
3. Install Rust with the `x86_64-pc-windows-gnu` target (`rustup target add x86_64-pc-windows-gnu`), needed for libdovi.
4. Run `./build-libmpv.sh [--jobs N]`. The result is in `%LOCALAPPDATA%\lanterna-deps\out` (`libmpv-2.dll`, the FFmpeg DLLs, `ffmpeg.exe`).

## Use your own build

Close Lanterna and replace `libmpv-2.dll` in its install folder (`%LOCALAPPDATA%\Programs\Lanterna`) with your build. Any libmpv that exports the standard libmpv 2.x client API works. To use your own FFmpeg, replace the FFmpeg DLLs and `ffmpeg.exe` there too (same FFmpeg major version, so the DLL names match).
