# Lanterna

A fast, beautiful desktop video player. Named after the *lanterna magica*, the projector that put moving pictures on the wall long before cinema.

- Plays almost everything, through [libmpv](https://mpv.io/).
- Opens files fast: from double click to first frame with no wait.
- Keeps the features most people use and drops the rest (no streaming server, transcoding wizard, skins or hundreds of advanced settings).

**Website:** https://lanternaplayer.com

**Download:** the latest installers (Windows `.exe`, macOS `.dmg`) are on the [Releases page](https://github.com/Franz-89/lanterna-player/releases/latest).

## Requirements

### Windows

- Windows 10 (version 1809 or later) or Windows 11, 64-bit.
- No administrator rights: the installer installs for the current user only.

The installer is not code-signed yet, so Windows SmartScreen may warn on first run: choose **More info**, then **Run anyway**.

### macOS

- macOS 14 Sonoma or later, on Apple Silicon or Intel (universal app).
- Open the `.dmg` and drag Lanterna to Applications.

The app is not notarized by Apple yet, so macOS blocks it on first launch: open **System Settings > Privacy & Security**, scroll down and choose **Open Anyway**.

## Architecture

| Part | Technology | Folder |
|---|---|---|
| Shared core (playback control, resume, playlists, settings, thumbnails) | Rust library over libmpv; Swift bindings via UniFFI planned for macOS | `core/` |
| Windows interface | Native, chosen after the prototypes (WinUI 3 or Win32 + DirectComposition) | `windows/` |
| macOS interface (in development on a separate branch) | Swift + AppKit | `macos/` |
| Prototypes | Throwaway experiments | `prototypes/` |
| Website (lanternaplayer.com, published with GitHub Pages) | Static HTML, CSS and JavaScript | `site/` |
| Site tour video | Remotion | `video/` |
| LGPL libmpv rebuild kit for users | Build script and component list | `libmpv/` |

Third-party binaries (libmpv) go in `vendor/`, which is not versioned.

The work plan is in [docs/plans/lanterna-plan.md](docs/plans/lanterna-plan.md). Specifications: [core](docs/core-spec.md), [Windows app](docs/windows-app-spec.md), [macOS app](docs/macos-app-spec.md).

## Development setup

Common to every platform:

1. Install Rust (stable, `rustup`) and ffmpeg with libx264 and libx265.
2. Generate the test videos: `bash tools/make-samples.sh` (writes `samples/`, not versioned).
3. Put libmpv where the tests and apps look for it, or set `LANTERNA_MPV_DLL` to its full path.
4. Run the core tests: `cargo test -p lanterna-core -- --test-threads=1`. Integration tests skip with a message when libmpv is missing.

### Windows

- Visual Studio Build Tools (C++ workload) and the Windows SDK.
- libmpv, LGPL: build it with `windows/tools/build-libmpv.sh`, which compiles mpv, FFmpeg, libplacebo, libass, dav1d and the rest from pinned source releases (SHA-256 checked) into `libmpv-2.dll` plus FFmpeg as shared DLLs (`avcodec-N.dll`, `avformat-N.dll`, ...) and a small `ffmpeg.exe`, which must stay in one folder. Install [MSYS2](https://www.msys2.org) (`C:\msys64`), open the **UCRT64** shell and install the build tools only: `pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,binutils,meson,ninja,nasm,pkgconf,cmake,python} make curl tar patch diffutils xz bzip2`, and Rust with `rustup target add x86_64-pc-windows-gnu` (libdovi, Dolby Vision; the script installs cargo-c into its cache). Then `windows/tools/build-libmpv.sh [--jobs N] [--clean]`. The result is in `%LOCALAPPDATA%\lanterna-deps\out` (`libmpv-2.dll`, the FFmpeg DLLs, `ffmpeg.exe`, `libmpv.dll.a`, `include/`, `licenses/`); copy all of it to `vendor/libmpv/` (`windows/build.rs` copies the DLLs and `ffmpeg.exe` next to `lanterna.exe`; the tests load libmpv with its own folder as DLL search path, so `LANTERNA_MPV_DLL` can point at a DLL in a folder that holds the FFmpeg DLLs too). The cache is outside the repository and the script is idempotent (a second run with nothing changed takes seconds).
- (A GPL build such as [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases) also works for development, and so does any other libmpv-2.dll, but releases must use the LGPL build; the installer ships its licences.)
- Build the player: `cargo build --release -p lanterna` → `target/release/lanterna.exe`.

### macOS

- Xcode (command line tools at least) and Homebrew.
- libmpv: `brew install mpv` provides `/opt/homebrew/lib/libmpv.dylib`, which the core tests find on their own. A self-contained build to ship inside the `.app` will be chosen in phase 4.
- Build and test only the core: `cargo test -p lanterna-core`. The `windows` crate is Windows-only, so do not build the whole workspace on macOS.
- The macOS shell (Swift + AppKit) goes in `macos/`; see phase 4 of the plan.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md), then open an [issue](https://github.com/Franz-89/lanterna-player/issues) or start a [discussion](https://github.com/Franz-89/lanterna-player/discussions). The maintainer reviews and merges every pull request.

## License

Copyright (C) 2026 Francesco Annunziato ([@Franz-89](https://github.com/Franz-89)), author and maintainer of Lanterna.

Lanterna is free software under the GNU General Public License, version 3 or later (GPL-3.0-or-later). See [LICENSE](LICENSE). libmpv and FFmpeg ship under their own LGPL licences. The Lanterna name and logo are trademarks, see [TRADEMARK.md](TRADEMARK.md).
