# Lanterna for macOS: specification

The macOS player: a native Swift + AppKit app (`macos/`) built on `lanterna-core`, reached through UniFFI bindings. It is the same product as the Windows app ([windows-app-spec.md](windows-app-spec.md)): same functions, same startup goals and the same in-window visual identity (colours, shapes, sizes, animations, the amber lantern), so Lanterna is recognisable on both systems. What belongs to the system follows macOS. The agent cards in `docs/agent/` hold the details; they are named below.

## Goals

- Two layers. The window frame and system integration are pure Mac: traffic-light buttons, menu bar, native fullscreen, `NSMenu` menus, Mac shortcuts (⌘ where Windows uses Ctrl), trackpad gestures, system font. Everything Lanterna draws over the video reproduces the Windows design from `shared/theme/theme.toml` and `windows/kit/src/theme.rs` (`docs/agent/features/theme.md`).
- Startup as fast as Windows: the player is created and the first file opened on background threads while AppKit starts, the window is black and dark from the first frame, and the main thread never blocks on mpv. `--measure` prints the same `LANTERNA_TIMING` line.
- When speed and look conflict, speed wins, but pick the cheaper effect that still looks finished (static glass tint, no live blur of the video).
- macOS 14 or later. The release app is universal (Apple Silicon and Intel).

## Design choices and reasons

- **Video through the libmpv render API into a `CAOpenGLLayer`.** mpv on macOS does not draw into a view we hand it (`wid` is not honoured there), so the app owns an OpenGL layer and asks the core's render context to draw each frame into it. This is the one place the core had to change for the Mac (a platform-neutral render context in `core/src/engine/mpv/render.rs`). Input stays with the app: `VideoView` and `VideoAreaView` return `nil` from `hitTest(_:)`. Details: `docs/agent/features/video-render-macos.md`, `docs/agent/integrations/libmpv-render.md`.
- **HDR through an EDR layer.** An HDR file on a screen with EDR headroom switches the layer to a 16-bit float `displayP3_PQ` layer and sets mpv's target options; otherwise the 8-bit SDR path is unchanged and mpv tone-maps. The decision waits for the first decoded frame so there is no SDR flash before an HDR picture (`macos/Sources/Lanterna/video/HDR.swift`).
- **360 video is projected by the app.** The render API uses mpv's old renderer, which rejects the core's shader, so `SpherePass.swift` renders the flat picture offscreen and projects it with a GLSL port of `core/shaders/equirect.glsl` (`docs/agent/features/video-360.md`).
- **Rust side in its own crate.** `macos/ffi` (`lanterna-ffi`) has its own `[workspace]` and `Cargo.lock` and wraps the core with UniFFI, so the root `Cargo.toml`, `Cargo.lock` and `core/` stay untouched by Mac needs. `uniffi` is pinned to one exact version because the Swift bindings must come from that same version (`docs/agent/integrations/uniffi-bridge.md`). Generated files (bindings, `ThemeValues.swift`, `StringTables.swift`) are not versioned.
- **SwiftPM, not an Xcode project.** A binary Xcode project cannot be merged or built from the command line. `macos/build.sh [debug|release] [--bundle|--no-bundle]` builds the FFI library, the Swift package and the `.app`; release is universal and bundles libmpv (`docs/agent/system/build-macos.md`).
- **Own libmpv build, LGPL.** Homebrew's mpv and FFmpeg are GPL and arm64 only. `macos/tools/build-deps.sh` builds libmpv and its libraries from pinned, checksummed sources for both architectures (mpv with `-Dgpl=false`, FFmpeg without `--enable-gpl`, `--enable-version3` or `--enable-nonfree`; network input is limited to http, https, tcp, tls and crypto, TLS through macOS Secure Transport and DASH through the system libxml2, so no TLS or XML library is bundled; the S/PDIF muxer is there for audio passthrough), and `tools/bundle-libmpv.py` copies them into `Contents/Frameworks` with `@rpath` install names. A debug build may fall back to Homebrew's libmpv. The app loads libmpv from `LANTERNA_MPV_DLL` if set, else from `Contents/Frameworks`.
- **Picture-in-Picture is a compact floating window, not the system's.** The one `PlayerWindow` is restyled (always on top, on every Space, aspect locked, a small bar) instead of using `AVPictureInPictureController` (`docs/agent/features/pip.md`).
- **Accessibility.** Controls are real views with VoiceOver labels and values; the seek and volume bars are sliders; OSD messages are announced with `NSAccessibility.post(.announcementRequested)` (Windows raises UI Automation notifications for the same messages). While VoiceOver runs, the controls do not auto-hide (`docs/agent/features/accessibility.md`).
- **Mac conventions.** One menu model builds both the menu bar and the right-click menu; bare `Q` does not quit (⌘Q does); ⌥ + arrows turn a 360 view. Windowing rules (size, audio window, memory) follow `docs/agent/features/window-management.md` and `audio-mode.md`.
- **Interface language** is generated into Swift tables from `shared/i18n/` plus `macos/i18n/` (Mac-only keys and overrides such as ⌘O in the empty-state hint); no file is read at run time (`docs/agent/features/i18n.md`, `docs/agent/system/shared-generators.md`).
- **Settings** live in `~/Library/Application Support/Lanterna` and are never shared with Windows.
- **Subtitle generation and translation** run in child processes (whisper-server, llama-server) on Apple Silicon only (Metal). The GPU budget is two thirds of the unified memory; there is no processor path, and Intel Macs get a clear "unavailable" reason. Translation is local only, as on Windows (`docs/agent/features/speech-ui-macos.md`, `speech-translation.md`).
- **TV casting** uses a Rust `CastCoordinator` in `macos/ffi/src/cast.rs`; the Local Network permission prompt appears when the user first opens the cast list (`docs/agent/features/cast-ui-macos.md`).
- **Series** (chapter skip, next episode, sleep timer): the logic is the core's (`SkipTracker`, `NextEpisode`, `SleepTimer`, episode labels), reached through the FFI crate. The buttons are plain views on the video area that follow the bar; the sleep action for the Mac goes through an Apple event to the login window (no admin rights, nothing is force-quit), asked after a cancellable 30 s countdown sheet. "Mark the intro" is not on macOS yet.

## Rejected approaches

- **mpv's own output into our `NSView` (`wid` with `vo=gpu-next` and MoltenVK).** It would have left the core unchanged, but mpv on macOS ignores `wid` and opens its own window; the render API passed the blur, live resize, native fullscreen and input checks.
- **Native Picture-in-Picture.** It only plays what an `AVSampleBufferDisplayLayer` shows, so every frame would leave mpv's OpenGL path through a GPU read-back, the HDR and 360 passes would have to be redone on it, and the window would have the system's controls instead of the Lanterna bar.
- **⌃ + arrows to turn a 360 view.** Mission Control uses them for Spaces.
- **A Windows-style window frame or controls on the Mac**, a live blur of the video, and an in-window look that drifts from the Windows app.

## Constraints and non-goals

- Do not change `core/` for Mac needs unless unavoidable; any such change is small, platform-neutral, covered by core tests and called out in the PR.
- The release app is ad-hoc signed only: no Developer ID signing or notarization yet (`.github/workflows/release.yml` tells users how to open it the first time).
- Visual changes made on Windows are brought to the Mac with the same values; only the Mac-specific differences above are adapted.
- Verification: `macos/build.sh release` without warnings, `swift test`, and `cargo test` and `cargo clippy --all-targets` in `macos/ffi`; UI checks use real input and window captures on the development Mac.
- **Subtitles menu.** The same order as Windows: tracks, load, Delay (±100 ms), Appearance (size, background, keep style), Second subtitle (track, show the original of a translation, ±50 ms delay, position), Synchronize with audio (percentage in the pill, Cancel, Undo; the subtitle file is never changed, the copy is kept in the app's data folder) and the speech entries. The second track, its delay and position are remembered per file; C hides and restores both tracks.
- **Gear panel and bar keyboard.** The gear button opens a glass panel above the bar (Speed, Subtitles, Audio, Chapters), settings stay in the menus; bar buttons have delayed tooltips; Tab moves a focus ring over the bar and Space/Return use it.
