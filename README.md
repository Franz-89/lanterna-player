# Lanterna

A fast, beautiful desktop video player. Named after the *lanterna magica*, the projector that put moving pictures on the wall long before cinema.

- Plays almost everything, through [libmpv](https://mpv.io/).
- Opens files fast: from double click to first frame with no wait.
- Keeps the features most people use and drops the rest (no streaming server, transcoding wizard, skins or hundreds of advanced settings).

## Architecture

| Part | Technology | Folder |
|---|---|---|
| Shared core (playback control, resume, playlists, settings, thumbnails) | Rust library over libmpv, bindings generated with UniFFI | `core/` |
| Windows interface | Native, chosen after the prototypes (WinUI 3 or Win32 + DirectComposition) | `windows/` |
| macOS interface | Swift + AppKit | `macos/` |
| Prototypes | Throwaway experiments | `prototypes/` |

Third-party binaries (libmpv) go in `vendor/`, which is not versioned.

The work plan is in [docs/plans/lanterna-plan.md](docs/plans/lanterna-plan.md).
