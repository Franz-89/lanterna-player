<p align="center">
  <img src="shared/brand/app.svg" width="96" alt="">
</p>

<h1 align="center">Lanterna</h1>

<p align="center">
  A fast, free desktop player for video, music, photos and 3D models.<br>
  Windows, macOS and Linux.
</p>

<p align="center">
  <a href="https://github.com/Franz-89/lanterna-player/releases/latest"><b>Download</b></a> ·
  <a href="https://lanternaplayer.com"><b>Website</b></a> ·
  <a href="https://lanternaplayer.com/formats.html"><b>Supported formats</b></a> ·
  <a href="https://lanternaplayer.com/compare.html"><b>Lanterna and VLC</b></a>
</p>

![Lanterna playing a video, with the control bar and a chapter preview over the seek bar](docs/images/readme/player.jpg)

Named after the *lanterna magica*, the projector that put moving pictures on the wall long before cinema. Free and open source.

## What it does

- **Raw 360° camera files.** Open Insta360 `.insv`, DJI `.osv` and 5.6K GoPro MAX `.360` files straight from the camera: Lanterna stitches the lenses while they play, and you drag to look around. [Camera models](https://lanternaplayer.com/formats.html)
- **Subtitles made on your computer.** Generate them from speech, translate them, sync them with the audio or show two at once. Write out the text of audio files too, with a translation into ten languages. The video is never uploaded; the models download only when you ask. On a Mac this needs Apple Silicon, and the Linux Flatpak does not translate.
- **Conversion.** Turn video, music and photos into other formats, many files at once: you pick a format, a quality and, for videos and photos, a size, and the originals are never changed.
- **Fast start.** 30% faster than VLC 3.0.24 from launch to first frame with a 1080p video, in [our benchmark](https://lanternaplayer.com/#speed) on a single Windows PC.
- **Series.** A folder is a playlist, in episode order, with intro skipping and a countdown to the next episode.
- **Photos.** 72 file types including camera RAW, HEIC and AVIF, with an editor for crop, light, colour, curves and effects.
- **3D models.** Turn glTF, OBJ, STL, FBX, 3MF, USD, Blender and other files around, with textures and wireframe.
- **TV and phone.** Send a video to a DLNA TV and control playback from your phone's browser, with no app to install.

Plays almost everything through [libmpv](https://mpv.io/). It leaves out what most people never open: no streaming server, skins or hundreds of advanced settings.

| Photo editor | 3D models |
|---|---|
| ![A desert road photo open in the Lanterna editor, with the light panel](docs/images/readme/photo-editor.jpg) | ![A 3D model of a lantern on a wooden post in Lanterna](docs/images/readme/model-3d.jpg) |

| Subtitles | Series and playlists |
|---|---|
| ![A video of a lighthouse with an English subtitle in Lanterna](docs/images/readme/subtitles.jpg) | ![The playlist panel with the episodes of a series](docs/images/readme/playlist.jpg) |

## Command line

The next version, after 1.2.0, also works from a terminal, with no window; version 1.2.0 and earlier do not have this.

```
lanterna convert <file|folder>... --to <format>
lanterna info <file>...
lanterna subtitles <file>...
lanterna transcribe <file>...
```

`lanterna <command> --help` lists the options. On Windows, Setup installs the command (open a new terminal afterwards); on macOS, choose **Install the Command Line Tool…** in the Lanterna menu; on Linux it works after the installation, and in the Flatpak it is `flatpak run io.github.franz_89.lanterna-player convert …`. Examples, use in scripts and the Flatpak's folders: [Lanterna from the command line](https://lanternaplayer.com/command-line.html).

## Download

The latest installers are on the [Releases page](https://github.com/Franz-89/lanterna-player/releases/latest).

### Windows

- Windows 10 (version 1809 or later) or Windows 11, 64-bit.
- Download the `.exe` and run it. No administrator rights: it installs for the current user only.

The installer and the program are code-signed (publisher "Open Source Developer Francesco Annunziato"). While the certificate is new, Windows SmartScreen may still warn on first run: choose **More info**, then **Run anyway**.

### macOS

- macOS 14 Sonoma or later, on Apple Silicon or Intel (universal app).
- Open the `.dmg` and drag Lanterna to Applications.

The app is not notarized by Apple yet, so macOS blocks it on first launch: open **System Settings > Privacy & Security**, scroll down and choose **Open Anyway**.

### Linux

- 64-bit PC (x86_64) or ARM (aarch64), any distribution with Flatpak and the Flathub remote, which provides the GNOME runtime.
- Install from the signed Lanterna repository, which also brings updates (`flatpak update` or the software center): `flatpak install --user https://lanternaplayer.com/flatpak/lanterna-player.flatpakref`.
- Or download the `.flatpak` file of your architecture from the release and run `flatpak install --user <file>`: it then updates from the same repository.

Packages and repository are signed with the Lanterna repository key (fingerprint `68E0 1876 44BF A42C 0652 0C93 B92B 0CDA 0C43 446C`), which Flatpak checks on every install and update. The repository is available from the first release that includes Linux.

## Architecture

| Part | Technology | Folder |
|---|---|---|
| Shared core (playback control, resume, playlists, settings, thumbnails) | Rust library over libmpv; Swift bindings via UniFFI for macOS | `core/` |
| Commands that run with no window | Rust library over the core, with a program of its own (Windows) | `cli/` |
| Windows interface | Native, Win32 + DirectComposition + Direct2D | `windows/` |
| macOS interface | Swift + AppKit | `macos/` |
| Linux interface | Rust + GTK4 + libadwaita | `linux/` |
| Interface texts shared by the three apps (ten languages) | TOML files read at build time | `shared/i18n/` |
| Website (lanternaplayer.com, published with GitHub Pages) | Static HTML, CSS and JavaScript | `site/` |
| Site tour video | Remotion | `video/` |
| LGPL libmpv rebuild kit for users | Build script and component list | `libmpv/` |

Third-party binaries (libmpv) go in `vendor/`, which is not versioned.

The work plan is in [docs/plans/lanterna-plan.md](docs/plans/lanterna-plan.md). Specifications: [agent cards](docs/agent/), [Windows app](docs/windows-app-spec.md), [macOS app](docs/macos-app-spec.md), [Linux app](docs/linux-app-spec.md).

## Development setup

Common to every platform:

1. Install Rust (stable, `rustup`) and ffmpeg with libx264 and libx265.
2. Generate the test videos: `bash tools/make-samples.sh` (writes `samples/`, not versioned).
3. Put libmpv where the tests and apps look for it, or set `LANTERNA_MPV_DLL` to its full path.
4. Run the core tests: `cargo test -p lanterna-core -- --test-threads=1`. Integration tests skip with a message when libmpv is missing.

### Windows

- Visual Studio Build Tools (C++ workload) and the Windows SDK.
- libmpv, LGPL: build it with `libmpv/build-libmpv.sh`, which compiles mpv, FFmpeg, libplacebo, libass, dav1d and the rest from pinned source releases (SHA-256 checked) into `libmpv-2.dll` plus FFmpeg as shared DLLs (`avcodec-N.dll`, `avformat-N.dll`, ...) and a small `ffmpeg.exe`, which must stay in one folder. Install [MSYS2](https://www.msys2.org) (`C:\msys64`), open the **UCRT64** shell and install the build tools only: `pacman -S --needed mingw-w64-ucrt-x86_64-{gcc,binutils,meson,ninja,nasm,pkgconf,cmake,python} make curl tar patch diffutils xz bzip2`, and Rust with `rustup target add x86_64-pc-windows-gnu` (libdovi, Dolby Vision; the script installs cargo-c into its cache). Then `windows/tools/build-libmpv.sh [--jobs N] [--clean]`. The result is in `%LOCALAPPDATA%\lanterna-deps\out` (`libmpv-2.dll`, the FFmpeg DLLs, `ffmpeg.exe`, `libmpv.dll.a`, `include/`, `licenses/`); copy all of it to `vendor/libmpv/` (`windows/build.rs` copies the DLLs and `ffmpeg.exe` next to `lanterna.exe`; the tests load libmpv with its own folder as DLL search path, so `LANTERNA_MPV_DLL` can point at a DLL in a folder that holds the FFmpeg DLLs too). The cache is outside the repository and the script is idempotent (a second run with nothing changed takes seconds).
- (A GPL build such as [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases) also works for development, and so does any other libmpv-2.dll, but releases must use the LGPL build; the installer ships its licences.)
- Build the player: `cargo build --release -p lanterna` → `target/release/lanterna.exe`.

### macOS

- Xcode (command line tools at least) and Homebrew.
- libmpv: `brew install mpv` provides `/opt/homebrew/lib/libmpv.dylib`, which the core tests find on their own. A self-contained build to ship inside the `.app` will be chosen in phase 4.
- Build and test only the core: `cargo test -p lanterna-core`. The `windows` crate is Windows-only, so do not build the whole workspace on macOS.
- The macOS shell (Swift + AppKit) goes in `macos/`; see phase 4 of the plan.

### Linux

The Linux app targets Fedora (GNOME on Wayland) first. Build dependencies: `gcc gcc-c++ git rsync ffmpeg rustup gtk4-devel libadwaita-devel libepoxy-devel libsecret-devel 'pkgconfig(mpv)' mpv-libs`, with ffmpeg from [RPM Fusion](https://rpmfusion.org) (Fedora's own `ffmpeg-free` has no H.264/HEVC decoders). Fedora installs libmpv as `/usr/lib64/libmpv.so.2`: set `LANTERNA_MPV_DLL` to that path for the core tests.

Without a Linux PC, develop in a virtual machine on a Mac with Apple Silicon (`linux/tools/vm/`):

1. `brew install --cask utm` and `brew install qemu`.
2. `linux/tools/vm/create-vm.sh`: downloads Fedora Cloud aarch64 (checksum verified), builds a cloud-init seed with your `~/.ssh/id_ed25519.pub` (user `lanterna`, no password, ssh only) and creates and starts the UTM VM "Lanterna Linux" (QEMU backend, 6 cores, 8 GB, 64 GB disk, OpenGL-accelerated `virtio-gpu-gl-pci` display).
3. `linux/tools/vm/vm.sh wait`, then `linux/tools/vm/vm.sh provision`: GNOME desktop with automatic login, RPM Fusion ffmpeg, the build dependencies and Rust; the VM reboots into GNOME.
4. Day to day, from the Mac: `vm.sh run <command>` copies the repository to `~/lanterna` in the VM (build outputs and samples stay in the VM) and runs the command there, for example `vm.sh run cargo test -p lanterna-core -- --test-threads=1`; `vm.sh gui <command>` runs it inside the GNOME session, so windows appear in UTM; `vm.sh ssh` opens a shell.

5. Run the Linux app in the VM: `vm.sh gui 'cd linux && cargo run --release -- <file>'` (the file is optional; without it the window shows the empty state). `--measure` prints the start-up timing line and quits. `LANTERNA_VIDEO=offload` selects the optional dmabuf video path (Wayland only, falls back to the default path on its own). Checks: `vm.sh run 'cd linux && cargo clippy -- -D warnings && cargo test && cargo fmt --check'`.

Install the Linux app for the current user (no root, everything under `~/.local`): `linux/tools/install-local.sh` builds the release binary and installs it as `~/.local/bin/lanterna`, with the desktop file (name, icon and the video file types it opens, so Lanterna appears among the apps and in "Open with") and the icons in `~/.local/share`. `--binary <path>` installs an already built binary instead of building. `linux/tools/install-local.sh --uninstall` removes exactly those files (the binary only if it is a regular file, so a symlink of your own at `~/.local/bin/lanterna` is left alone). The installed app finds the system libmpv (`libmpv.so.2`) on its own; `LANTERNA_MPV_DLL` is only for development builds.

Flatpak (the package meant for Flathub, in `linux/flatpak/`): the manifest `io.github.franz_89.lanterna-player.yml` uses the GNOME 51 runtime, builds libass, uchardet, FFmpeg, libplacebo, libdisplay-info and libmpv (LGPL) and the speech engine whisper.cpp (only its `whisper-server`, built with Vulkan so the graphics card can do the recognition; shaderc is built just for its `glslc` shader compiler and removed after the build) from pinned sources, and builds the app offline from the crate list in `cargo-sources.json`. To build and install it for the current user on any distribution:

1. Once: install `flatpak` and `flatpak-builder` (Fedora: `sudo dnf install flatpak-builder`) and add Flathub: `flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo`.
2. From the repository root: `flatpak-builder --user --install --force-clean --install-deps-from=flathub --state-dir ~/fp/state ~/fp/build linux/flatpak/io.github.franz_89.lanterna-player.yml`. The first build downloads the runtime and SDK and compiles FFmpeg, mpv and whisper.cpp with Vulkan (tens of minutes; shaderc makes it much longer than it was before the speech engine); later builds reuse the cache in `~/fp/state` and only rebuild what changed. Where FUSE is not usable (the VM), add `--disable-rofiles-fuse`.
3. Run it from the overview or with `flatpak run io.github.franz_89.lanterna-player [file]`; `flatpak uninstall --user io.github.franz_89.lanterna-player` removes it.

To install it on another PC without building there, make a single-file bundle: build with `--repo ~/fp/repo` instead of `--user --install` (same command otherwise), then `flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo ~/fp/repo lanterna.flatpak io.github.franz_89.lanterna-player`. On the other PC, `flatpak install --user lanterna.flatpak` installs it and fetches the GNOME runtime from Flathub if needed (add `--reinstall` to replace an older bundle). A bundle is built for one architecture (the build machine's) and does not update itself. `flatpak uninstall` keeps the settings in `~/.var/app/io.github.franz_89.lanterna-player/`; add `--delete-data` to remove them. While the native per-user install is also present, its desktop entry hides the Flatpak's (same app ID) and only one of the two runs at a time.

Releases are distributed through a signed Flatpak repository of our own at `https://lanternaplayer.com/flatpak`: the Release workflow builds the bundles on branch `stable`, signs the commits and the bundles with the key `FLATPAK_GPG_FPR` (private key in the `FLATPAK_GPG_PRIVATE_KEY` secret, public key in `linux/flatpak/lanterna-repo.gpg`) and points them at the repository; when the release is published, `.github/workflows/pages.yml` runs `linux/flatpak/build-repo.sh`, which imports the bundles into a signed repository with AppStream data, writes `lanterna.flatpakrepo` and `lanterna-player.flatpakref`, checks that the right key is accepted and a wrong one rejected, and deploys it with the site. Dry run: run "Deploy site to GitHub Pages" by hand with the id of a Release workflow run.

Not on Flathub: its policy does not accept AI-generated or AI-assisted manifests or submission pull requests and generally rejects very young projects. A submission would also need the screenshots named in the AppStream file and a `git` source with a release tag in place of the local `dir` source of the app module. Details in the Distribution section of [docs/linux-app-spec.md](docs/linux-app-spec.md).

After a change to `linux/Cargo.lock`, regenerate the crate list with `flatpak-cargo-generator.py` from [flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo) (needs the Python packages `aiohttp` and `tomlkit`): `python3 flatpak-cargo-generator.py linux/Cargo.lock -o linux/flatpak/cargo-sources.json`. The AppStream file is `linux/data/io.github.franz_89.lanterna-player.metainfo.xml` (check it with `appstreamcli validate`).

Continuous integration (`.github/workflows/linux.yml`, x86_64): on pushes and pull requests for `main` and `linux-development` that touch `linux/` or `core/`, one job builds the app in a Fedora container (GTK and libadwaita are newer than Ubuntu runners have) and runs clippy with `-D warnings`, the tests and `cargo fmt --check`; another builds the Flatpak from the manifest with the flatpak-builder cache and uploads the x86_64 bundle (`lanterna.flatpak`) as a downloadable artifact of the run. Tests that need libmpv, sample videos, a display or a GPU are not run there.

The Linux app is integrated with GNOME: the keyboard's media keys and the media controls in the date menu work through MPRIS (title, picture, previous, play/pause, next; `playerctl` too), the screen does not blank and the PC does not sleep while a video plays, 360 videos can be dragged to look around, Picture-in-Picture keeps a small window (on Wayland the app cannot keep it on top: GNOME's Alt+Space menu does), and the controls are described to screen readers such as Orca. HDR videos play tone-mapped to SDR; real HDR output is not available yet (see the HDR section of [docs/linux-app-spec.md](docs/linux-app-spec.md)).

Timings measured in the VM only compare versions with each other: the GPU is virtual and video decoding is software-only there.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md), then open an [issue](https://github.com/Franz-89/lanterna-player/issues) or start a [discussion](https://github.com/Franz-89/lanterna-player/discussions). The maintainer reviews and merges every pull request.

## License

Copyright (C) 2026 Francesco Annunziato ([@Franz-89](https://github.com/Franz-89)), author and maintainer of Lanterna.

Lanterna is free software under the GNU General Public License, version 3 or later (GPL-3.0-or-later). See [LICENSE](LICENSE). libmpv and FFmpeg ship under their own LGPL licences. The Lanterna name and logo are trademarks, see [TRADEMARK.md](TRADEMARK.md).
