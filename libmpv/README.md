# libmpv for Lanterna on Windows

Lanterna for Windows ships `libmpv-2.dll`, an LGPL build of [mpv](https://mpv.io/) and FFmpeg with the libraries listed in [COMPONENTS.txt](COMPONENTS.txt). This folder holds what you need to rebuild it, as the LGPL requires:

- [build-libmpv.sh](build-libmpv.sh): the script that builds the DLL from the unmodified source release archives (pinned versions, SHA-256 checked, exact build flags).
- [COMPONENTS.txt](COMPONENTS.txt): every component with its version, licence and source URL, plus the rebuild steps.

## Rebuild

1. Install [MSYS2](https://www.msys2.org) and open the **UCRT64** shell.
2. Install the build tools: `pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,binutils,meson,ninja,nasm,pkgconf,cmake,python} make curl tar patch diffutils xz bzip2`.
3. Install Rust with the `x86_64-pc-windows-gnu` target (`rustup target add x86_64-pc-windows-gnu`), needed for libdovi.
4. Run `./build-libmpv.sh [--jobs N]`. The result is in `%LOCALAPPDATA%\lanterna-deps\out`.

## Use your own build

Close Lanterna and replace `libmpv-2.dll` in its install folder (`%LOCALAPPDATA%\Programs\Lanterna`) with your build. Any libmpv that exports the standard libmpv 2.x client API works.
