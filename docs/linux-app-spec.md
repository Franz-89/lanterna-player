# Lanterna for Linux — specification (phase 6)

The Linux player: a native Rust app built with GTK4 and libadwaita on top of `lanterna-core`, used directly (no FFI layer, as on Windows). Same product as the Windows and Mac apps ([windows-app-spec.md](windows-app-spec.md), [macos-app-spec.md](macos-app-spec.md)): same layout, behaviour, startup goals and the same in-window visual identity (colours, shapes, sizes, animations, the amber lantern). What belongs to the system follows GNOME: client-side window frame with a header bar, popover menus instead of a menu bar, GNOME fullscreen, Ctrl shortcuts, desktop file and MIME types, MPRIS for media keys. This is production code: structure it in modules, no debug leftovers.

## Intent

- Third platform, built with the same care as the other two: fast startup, smooth video, the recognisable Lanterna look. "Optimised for Linux" means native to the Linux desktop (GTK4, Wayland first, X11 still working) and using the cheapest video path Linux offers, not a port of the Windows code.
- Developed on the Mac inside a UTM virtual machine, because no Linux PC is available (decided 2026-12-17).

## Goals, non-goals, anti-goals

- Goals: same functions as Windows and Mac; Wayland and X11 both work; startup as close to the other platforms as the hardware allows; same in-window design, with values copied from `windows/src/theme.rs` and `windows/src/ui/`.
- Non-goals for now: distribution packages (Flatpak, .deb, .rpm) and an x86_64 build — they come in 6.C, after the app works. KDE-specific integration. HDR (Linux HDR support in compositors and mpv is still uneven: revisit in 6.B).
- Anti-goals: an app that looks like a Windows port (fake title bar buttons, Windows menus); any copy of the Windows drawing code that ties Linux to Direct2D concepts; numbers from the VM presented as real performance.

## Development environment

- UTM (free) on this Mac, QEMU backend (Apple's virtualization backend has no 3D for Linux guests), display device with OpenGL acceleration (`virtio-gpu-gl`), Fedora Workstation, latest release, aarch64: GNOME on Wayland, recent GTK4, Mesa and mpv.
- The user installs UTM and Fedora once (~15 minutes, guided). Then everything goes through SSH from the Mac: the repo is cloned inside the VM, builds and tests run there natively (aarch64), the app is launched on the VM's Wayland session. Claude checks the window with screenshots of the UTM window (computer use).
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

- Decision: build A first as the working baseline (step 6.0), then B as the Linux-optimised path with A as its fallback (6.A). In the VM, B is checked only for correctness (it runs, falls back cleanly, no visual defects), because the VM cannot show its real benefit. B stays opt-in (`LANTERNA_VIDEO=offload`) until a test on a real Linux PC confirms it is faster; then it becomes the default with automatic fallback to A. C is rejected. (Builder's call, accepted.)
- B as built (step 13): GBM buffers (XRGB8888, a modifier both GTK and EGL accept) on the render node of GTK's EGL display, imported into a GL context of our own made from the window's surface; mpv draws into them unflipped; the GPU fence goes into the dmabuf (`EGL_ANDROID_native_fence_sync` + `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`, `glFinish` without it); up to 4 buffers, a buffer is reused only after GTK released every texture made from it, and the GPU first waits for the compositor's reads (`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` + `eglWaitSyncKHR`, else a CPU `poll` of at most 20 ms), for drivers without implicit sync. Buffers are freed on the main thread only (GTK's release callback just lowers a use count); the path redraws on resize and on a change of the surface scale. libgbm and the EGL extensions are loaded at run time. Falls back to A, with one log line, when it is not a Wayland session or anything fails before or after the first frame (after: the renderer moves to a new `GtkGLArea` and the video track is selected again, playback continues). GTK offloads only when nothing clips the video: in a normal window the rounded corners clip it, so GTK composites the dmabuf (no copy, but no subsurface either); fullscreen it is a subsurface under the window, with the controls on top. Test switch: `LANTERNA_OFFLOAD_FAIL=gbm|import|frame`.
- Input stays with the app, as on the other platforms: the core already sets `input-default-bindings=no` and `input-vo-keyboard=no`; the video widget takes no focus or events.

## Startup (must match Windows and Mac)

- `--measure` prints the same `LANTERNA_TIMING` line (window visible, file loaded, first frame, ms from process start).
- Player creation and file opening run on a background thread started at the beginning of `main`; on Linux that thread waits for the window's first paint before loading libmpv (in the VM, doing it in parallel with GTK start-up delayed the window by ~150 ms), and the video widget is added to the window after that first paint; the window is presented before the first frame; black background from the first frame, dark style forced (`AdwStyleManager` force dark), no white flash.
- Never block the GTK main loop on mpv: core listener callbacks hop to the main loop (`glib::MainContext` channel, coalescing state updates).
- Single instance through `GApplication` (`HANDLES_OPEN`): opening a file while running reuses the window.

## Interface

- Window frame: `AdwApplicationWindow`; a transparent header bar overlaid on the video, with the GNOME close button and the primary menu, fading with the controls.
- Everything drawn over the video (bottom bar, seek bar and preview, OSD, centre glyph, empty state with the lantern, settings and about panels, 360 compass) is custom GTK widgets drawn with `GtkSnapshot`, reproducing the Windows design and values. Fonts: the system UI font (Cantarell / Adwaita Sans), as the Mac uses its system font.
- Menus: popover menus (`GtkPopoverMenu`) for the context menu and the primary menu, same entries as Windows.
- Shortcuts: same as Windows (Ctrl).
- Accessibility: GTK4's accessibility (AT-SPI) on the custom widgets, same names and roles as Windows UIA.

## Phases

- 6.0 Prototype: VM setup, minimal window playing a file with approach A, `--measure`. Pass criteria: `samples/` 1080p H.264 plays without visible stutter in the VM; live resize and fullscreen show no black or stale frames in UTM screenshots taken during the action; `--measure` numbers are recorded in the plan as the VM baseline (no target, see Limits). Only 6.0 is planned in detail now; the 6.A plan is written at the end of 6.0 with what it taught.
- 6.A App base: player controller, overlay widgets and design, input, window memory, empty state, settings, thumbnails, approach B.
- 6.B Linux integrations: MPRIS (media keys, GNOME media controls), desktop file and MIME types, drag and drop, inhibit screensaver during playback, 360 video, HDR review.
- 6.C Distribution: Flatpak (Flathub) first, x86_64 build and tests on GitHub Actions, licences.

## Left to the builder

- Module layout inside `linux/src`, mirroring `windows/src` where it helps.
- How to share `theme.rs` values (copy with a "keep in sync" note, as the Mac does).
- VM sizing (CPU, RAM, disk) and how the repo reaches the VM (clone + push/pull, or a shared folder).
