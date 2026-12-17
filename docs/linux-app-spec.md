# Lanterna for Linux — specification (phase 6)

The Linux player: a native Rust app built with GTK4 and libadwaita on top of `lanterna-core`, used directly (no FFI layer, as on Windows). Same product as the Windows and Mac apps ([windows-app-spec.md](windows-app-spec.md), [macos-app-spec.md](macos-app-spec.md)): same layout, behaviour, startup goals and the same in-window visual identity (colours, shapes, sizes, animations, the amber lantern). What belongs to the system follows GNOME: client-side window frame with a header bar, popover menus instead of a menu bar, GNOME fullscreen, Ctrl shortcuts, desktop file and MIME types, MPRIS for media keys. It is production code, split in modules (see Modules).

## Intent

- Third platform, built with the same care as the other two: fast startup, smooth video, the recognisable Lanterna look. "Optimised for Linux" means native to the Linux desktop (GTK4, Wayland first, X11 still working) and using the cheapest video path Linux offers, not a port of the Windows code.
- Developed on the Mac inside a UTM virtual machine, because no Linux PC is available (decided 2026-12-17).

## Goals, non-goals, anti-goals

- Goals: same functions as Windows and Mac; Wayland and X11 both work; startup as close to the other platforms as the hardware allows; same in-window design, with values copied from `windows/src/theme.rs` and `windows/src/ui/`.
- Non-goals for now: distribution packages (Flatpak, .deb, .rpm) and an x86_64 build — they come in 6.C, after the app works. KDE-specific integration. HDR (Linux HDR support in compositors and mpv is still uneven: revisit in 6.B).
- Anti-goals: an app that looks like a Windows port (fake title bar buttons, Windows menus); any copy of the Windows drawing code that ties Linux to Direct2D concepts; numbers from the VM presented as real performance.

## Development environment

- UTM (free) on this Mac, QEMU backend (Apple's virtualization backend has no 3D for Linux guests), display device with OpenGL acceleration (`virtio-gpu-gl`), Fedora Workstation, latest release, aarch64: GNOME on Wayland, recent GTK4, Mesa and mpv.
- The user installs UTM and Fedora once (~15 minutes, guided). Then everything goes through SSH from the Mac: the repo is cloned inside the VM, builds and tests run there natively (aarch64), the app is launched on the VM's Wayland session. The window is checked with screenshots of the UTM window and driven with `ydotool` (synthetic keyboard and mouse input inside the VM); the launch command is `vm.sh gui 'cd linux && cargo run --release -- <file>'`.
- X11: current Fedora GNOME has no X11 session; X11 is checked under XWayland (`GDK_BACKEND=x11`) during development, and on native X11 on the real-PC test before release.
- Decoding: the VM has no hardware video decoder, so mpv decodes in software there; smoothness in the VM is judged on 1080p H.264 only, not on 4K HEVC.
- Limits, accepted: the VM is ARM while most Linux users are x86_64 (an x86_64 build and test run on GitHub Actions comes in 6.C); the GPU is virtual, so `--measure` numbers in the VM only compare versions with each other; the zero-copy video path (below) can be written and fall back correctly in the VM, but its real benefit is confirmed only on a real Linux PC (a live USB is enough) before release.

## Branch and repository

- Branch `linux-development`, created from `macos-development`: it already holds the libmpv render context in `core/src/mpv.rs` (added for the Mac, not yet on `initial-development`), which Linux needs on Wayland. `origin/initial-development` is then merged in. Updates from both branches are merged (never rebased).
- Each step has its own branch `linux-development-stepN-…` and a PR into `linux-development`.
- Everything Linux lives in `linux/`: a Rust crate `lanterna-linux` with its own `[workspace]` (own `Cargo.lock`, target dir `linux/target/`), depending on `lanterna-core` by path. Root `Cargo.toml`, `Cargo.lock` and `core/` stay untouched unless unavoidable (called out in the PR and carried to the other branches).
- Build dependencies (Fedora): `gtk4-devel`, `libadwaita-devel`, `mpv-libs`, `libepoxy-devel`; documented in the README. Fedora's own ffmpeg has no H.264/HEVC decoders, so the VM enables RPM Fusion and swaps in its full `ffmpeg` (standard for Fedora video users). The core loads libmpv at run time (`dlopen`, path from `PlayerConfig`), as on the other platforms.
- Application ID: `io.github.franz_89.Lanterna` (the Mac's `io.github.franz-89.lanterna` with the hyphen turned into an underscore, as Flathub requires; it names the desktop file, the icon, single instance and MPRIS, and cannot change after a Flathub release).

## Approaches considered for video output

| | A. `GtkGLArea` + render API | B. render API into dmabuf + `GtkGraphicsOffload` | C. mpv's own Wayland output (`vo=dmabuf-wayland`) |
|---|---|---|---|
| How | mpv draws each frame into the GL area's framebuffer; GTK composites it with the overlay (what Celluloid does) | mpv draws into our own GL framebuffer backed by a dmabuf; we hand it to GTK as a `GdkDmabufTexture` inside `GtkGraphicsOffload`, which can give it to the compositor as its own subsurface (no copy, overlay stays on top) | mpv decodes straight to dmabuf and puts it on a Wayland subsurface |
| Speed | One extra composite per frame | Zero copy when the compositor accepts it; falls back to A-like compositing otherwise | Best |
| Fit | Proven, X11 and Wayland | GTK ≥ 4.14, Wayland only for the offload; more code | GTK gives no way to hand mpv a subsurface: not usable inside a GTK window |

- Decision: build A first as the working baseline, then B as the Linux-optimised path with A as its fallback. In the VM, B is checked only for correctness (it runs, falls back cleanly, no visual defects), because the VM cannot show its real benefit. B stays opt-in (`LANTERNA_VIDEO=offload`) until a test on a real Linux PC confirms it is faster; then it becomes the default with automatic fallback to A. C is rejected. (Builder's call, accepted.)
- B as built: GBM buffers (XRGB8888, a modifier both GTK and EGL accept) on the render node of GTK's EGL display, imported into a GL context of our own made from the window's surface; mpv draws into them unflipped; the GPU fence goes into the dmabuf (`EGL_ANDROID_native_fence_sync` + `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`, `glFinish` without it); up to 4 buffers, a buffer is reused only after GTK released every texture made from it, and the GPU first waits for the compositor's reads (`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` + `eglWaitSyncKHR`, else a CPU `poll` of at most 20 ms), for drivers without implicit sync. Buffers are freed on the main thread only (GTK's release callback just lowers a use count); the path redraws on resize and on a change of the surface scale. libgbm and the EGL extensions are loaded at run time. Falls back to A, with one log line, when it is not a Wayland session or anything fails before or after the first frame (after: the renderer moves to a new `GtkGLArea` and the video track is selected again, playback continues). GTK offloads only when nothing clips the video: in a normal window the rounded corners clip it, so GTK composites the dmabuf (no copy, but no subsurface either); fullscreen it is a subsurface under the window, with the controls on top. Test switch: `LANTERNA_OFFLOAD_FAIL=gbm|import|frame`.
- Input stays with the app, as on the other platforms: the core already sets `input-default-bindings=no` and `input-vo-keyboard=no`; the video widget takes no focus or events.

## Startup (must match Windows and Mac)

- `--measure` prints the same `LANTERNA_TIMING` line (window visible, file loaded, first frame, ms from process start) and appends it to `timings.log` in the data directory.
- Order: `main` starts a background thread at once; GTK builds the window and shows it with a black background, the dark style forced (`AdwStyleManager` force dark) so there is no white flash; the window is presented before the first frame. The thread creates the player and opens the file, but waits for the window's first paint before loading libmpv (in the VM, doing it in parallel with GTK start-up delayed the window by ~150 ms). After that first paint the video widget is added to the window; with no file, the empty state widget is added then too (drawing it earlier cost ~150 ms).
- Never block the GTK main loop on mpv: core listener callbacks hop to the main loop through the controller's bridge, which keeps at most one state update pending (coalescing), and commands to the player go through a thread that coalesces them per key.
- Single instance through `GApplication` (`HANDLES_OPEN`): opening a file while running reuses the window; a file that does not exist shows the message "Impossibile aprire il file" in the OSD and playback continues; a file mpv cannot play returns to the empty state with the same message.
- Settings are loaded at start and saved at exit (also on SIGTERM and SIGINT); volume is saved shortly after each change.

## Interface

- Window frame: `AdwApplicationWindow`; a transparent header bar overlaid on the video, with the title, the primary menu button and the GNOME close button, fading with the controls. Minimum size 480x270; the first size fits the video to 70% of the monitor size (Wayland gives no work area), once, unless the user has already resized the window.
- Everything drawn over the video (bottom bar, seek bar and preview, OSD, centre glyph, empty state with the lantern, settings and about panels) is custom GTK widgets drawn with `GtkSnapshot` and pre-rendered Cairo surfaces, reproducing the Windows design and values (glass gradients are static, no live blur: it costs frames in GTK's compositing). Fonts: the system UI font (Cantarell / Adwaita Sans), as the Mac uses its system font. One `Layer` widget above the video draws all of it and takes no input: a coordinator hit-tests the pointer and gestures against the bar.
- Controls: bottom bar (play/pause, previous/next file, elapsed time, duration or remaining time on click, volume with mute, subtitles, fullscreen) with the adaptive widths of Windows; seek bar with chapters, a tooltip with time and chapter, and a preview thumbnail made by a worker thread that owns the core `ThumbnailGenerator` (second headless mpv, only the latest request is served, 80 ms after the last pointer move); dragging sends keyframe seeks at a limited rate and the exact seek on release. Controls and cursor hide after 2 s of playback without input (never while paused, over a control or with a panel open).
- Menus: one model (`menu.rs`) feeds both the context menu (right click, Shift+F10, Menu key) and the primary menu button (F10): audio track, subtitles (with "off" and "load subtitles"), speed 0.5-2, aspect ratio (automatic, 16:9, 4:3, 21:9, 1:1; back to automatic on each new file), open file, settings, about. They are `GtkPopoverMenu`s built from a fresh `GMenu` on every opening. The key labels in the entries are hints only; keys are handled by the controller of the window, which is suspended while a menu is open (Esc closes the menu without leaving fullscreen). No "always on top" (Wayland), no Picture-in-Picture and no 360 entries yet.
- Shortcuts: the Windows table with Ctrl (`input.rs`, a pure table with its own tests): Ctrl+O open, Ctrl+, settings, Ctrl+S screenshot, Ctrl+Q and Ctrl+W quit (as GNOME) and plain Q; Space/K pause, arrows seek and volume, Shift+arrows frame or minute, J/L +-10 s, M mute, [ and ] speed, Backspace speed reset, PageUp/PageDown chapters, N/P next and previous file of the folder, S subtitles, A audio, F/F11/Enter/Alt+Enter fullscreen, Esc leaves fullscreen, Print screenshot, Tab and Shift+Tab move the keyboard focus over the controls (Space or Enter then activates the focused one). The wheel changes the volume. Single click toggles pause after the double-click time; double click toggles fullscreen; dragging the video area moves the window (`begin_move`).
- Empty state: the amber lantern, name, hint and "Open file" button; a `GtkFileDialog` with a video filter, and a `GtkDropTarget` for files dropped on the window; errors appear in the OSD, never in dialogs.
- Settings and about: panels drawn by hand like on Windows (not `AdwPreferencesWindow`), on the right edge of the video (slide 30 px and fade in 260 ms, the bar narrows to the free space). Settings rows: preferred audio language, preferred subtitle language (initial values from `LC_ALL`/`LC_MESSAGES`/`LANG`), subtitle mode (auto, always, never), remember position, hardware decoding, seek step, volume step; changes apply at once and go to `settings.toml`. The about panel shows the version, a short description and the third-party licence list, read from `licenses/` next to the executable or in the shared data directories; with none installed it says "Licenze non disponibili".
- Subtitles stay above the bar: the core receives a bottom inset equal to the bar height plus margins (`set_subtitle_bottom_inset`), updated on bar fades, resize, fullscreen and each new file.
- Window memory: only size and maximised state (x and y are always 0: Wayland gives an app no window position); volume is remembered too.
- Accessibility: GTK4's accessibility (AT-SPI) on the custom widgets, same names and roles as Windows UIA, comes with the integrations phase.

## Environment variables

- `LANTERNA_MPV_DLL`: path of the libmpv shared library to load at run time; default is the distribution's own (on Fedora `/usr/lib64/libmpv.so.2`).
- `LANTERNA_VIDEO=offload`: selects the optional dmabuf video path (see Approaches).
- `LANTERNA_OFFLOAD_FAIL=gbm|import|frame`: forces a failure of the offload path to test the fallback.

## Modules (`linux/src`)

- `main.rs`: application, `--measure`, signal handling, single instance. `startup.rs`: player creation and file opening on the background thread. `controller.rs`: the one place that knows what is playing (bridge from the core to the main loop, commands, settings load and save). `window.rs`: window and header bar. `timing.rs`: `--measure`. `theme.rs`, `strings.rs`: values and texts copied from the Windows app (keep in sync; Italian for now). `input.rs`, `menu.rs`: pure models of the keys and the menus. `gl.rs`: GL function lookup for libmpv (GLX or EGL, whichever created GTK's context). `mpris.rs`: media controls on the session bus (MPRIS), with GIO's D-Bus API. `inhibit.rs`: holds the screen and sleep inhibitors while a file plays. `util.rs`: small helpers.
- `video.rs` and `video/`: the video surface (`VideoFrame`, one widget, two paths): `glarea.rs` and `offload.rs` with `dmabuf.rs`.
- `ui/`: the controls and panels. Pure models without GTK (`layout.rs`, `model.rs`, `settings.rs`, `about.rs`, `scrub.rs`, `anim.rs`, `open.rs`) and the parts that draw or touch GTK (`layer.rs`, `paint.rs`, `raster.rs`, `panel.rs`, `panel_ui.rs`, `menus.rs`, `commands.rs`, `empty.rs`, `thumb.rs`, `mod.rs` as the coordinator).

## Wayland limits and workarounds

- Wayland gives an app no say over window position or always-on-top, so the window memory has no position and there is no "always on top" entry.
- mpv 0.40 and 0.41 create a `glFenceSync` for every frame drawn through the render API and never delete it (mpv issue 17217, fixed after 0.41). With virgl each fence is a `sync_file` descriptor, so the process stopped at 1024 descriptors after about 35 s. The core hands libmpv a `glFenceSync` that creates nothing (what fixed versions do) and turns off `vd-lavc-dr`, the only other use of fences; this also applies to the Mac's render API.
- X11 is reached through XWayland (`GDK_BACKEND=x11`); the offload path falls back to `GtkGLArea` there.
- No HDR output: HDR files play tone-mapped to the SDR output.

## Phases

- 6.0 Prototype: VM setup, a window playing a file with approach A, `--measure`; its numbers are the first VM baseline.
- 6.A App base (done): controller, overlay widgets and design, input, menus, settings and about, window memory, empty state, thumbnails, approach B as an option; verified end to end in the VM like a new user (empty state, open, controls, seek drag with preview, every shortcut, menus, settings that persist, fullscreen with subtitles, next and previous file, quit) and on the long-run and failure cases (truncated file, missing file, 10 minutes of playback with stable memory and descriptors).
- 6.B Linux integrations: MPRIS (media keys, GNOME media controls), app icon, desktop file and MIME types, accessibility, drag and drop to the launcher, inhibit screensaver during playback, 360 video (today a 360 file plays as the flat equirectangular picture), HDR review, Picture-in-Picture.
- 6.C Distribution: Flatpak (Flathub) first, x86_64 build and tests on GitHub Actions, licences, a run on a real Linux PC (optimised path, native X11).
