# Lanterna for Linux: specification

The Linux player: a native Rust app (`linux/`, crate `lanterna-linux`) built with GTK 4 and libadwaita on top of `lanterna-core`, used directly with no FFI layer, as on Windows. It is the same product as the Windows and Mac apps ([windows-app-spec.md](windows-app-spec.md), [macos-app-spec.md](macos-app-spec.md)): same functions, startup goals and in-window visual identity. What belongs to the system follows GNOME: a client-side window with a header bar, popover menus instead of a menu bar, Ctrl shortcuts, desktop file and MIME types, MPRIS for media keys. The agent cards in `docs/agent/` hold the details; they are named below.

## Goals

- Native to the Linux desktop (GTK 4, Wayland first, X11 still working) and using the cheapest video path Linux offers, not a port of the Windows drawing code.
- Startup as close to the other platforms as the hardware allows: the window is shown black with the dark style forced (`AdwStyleManager`), the player is created on a background thread, and the GTK main loop never blocks on mpv. `--measure` prints the same `LANTERNA_TIMING` line.
- Everything drawn over the video is custom GTK widgets (`GtkSnapshot` and pre-rendered Cairo surfaces) reproducing the shared design values in `shared/theme/theme.toml`, with the system UI font. Glass is static, never a live blur (it costs frames in GTK's compositing).
- The package is a Flatpak on the GNOME 51 runtime, served from Lanterna's own signed repository; the app needs GTK 4.20 and libadwaita 1.8 or later (`linux/Cargo.toml`).

## Design choices and reasons

- **Video: `GtkGLArea` baseline, dmabuf offload as an option.** mpv's render API draws into the GL area (`docs/agent/features/video-render-linux.md`). A second path draws into GBM/dmabuf buffers that GTK hands to the compositor through `GtkGraphicsOffload` (no copy on Wayland when nothing clips the video) and falls back to the GL area, with one log line, on any failure. The offload path is opt-in with `LANTERNA_VIDEO=offload` and still is: it stays opt-in until a test on a real Linux PC confirms it is faster (development only had a VM with a virtual GPU). `LANTERNA_OFFLOAD_FAIL=gbm|import|frame` forces a failure to test the fallback.
- **Input stays with the app.** The video widget takes no focus or events; one transparent `Layer` widget above it draws the controls and a coordinator hit-tests the pointer against them. The core already turns mpv's own bindings off.
- **Session end.** GTK 4.22 and later always registers the application with the session manager (the `register-session` property is ignored), so only `query-end` handling and the signal routine are Lanterna's own (`linux/src/app/session_end.rs`).
- **Window sizing on Wayland.** An app cannot set a window's position or keep it above others, so only the size is remembered and Picture-in-Picture shows a hint to use the GNOME window menu (Alt+Space, "Always on Top"). A fractional screen scale draws a `GtkGLArea` at the next whole scale, so "Original" size is not 1:1 pixels there (`docs/agent/features/window-management.md`, `pip.md`).
- **mpv fence leak workaround.** mpv 0.40 and 0.41 leak a `glFenceSync` per frame through the render API; the core hands libmpv a fence function that creates nothing (`core/src/engine/mpv/render.rs`). It applies to the Mac render API too.
- **360 video is projected by the app** with a GLSL port of the core shader, in both video paths (`docs/agent/features/video-360.md`).
- **Accessibility (AT-SPI).** Because the layer is drawn, each control is exposed as a non-widget `GtkAccessible` object with the names and values the Windows UI Automation bridge uses; the tree is built only when assistive technology asks (`docs/agent/features/accessibility.md`).
- **Series.** Skip buttons for intro, recap, credits and preview chapters (setting "Skip intro and credits": ask, auto, never; X key), a next-episode button with a 10 s countdown (Enter plays now, Esc cancels; setting "Next episode automatically"), "S01E04 · Title" labels in the playlist panel, and in picture-in-picture the next episode starts by itself at the end of the file, and a sleep timer (T key, Playback ▸ Sleep timer, gear row) that pauses, closes Lanterna, suspends or shuts down after a cancellable 30 s countdown through logind; when the timer set to shut down ends during a conversion, the shutdown waits for it before its countdown, and resuming playback, another timer or another sleep action cancels the wait; while the countdown is open or the shutdown waits, suspend is inhibited (`docs/agent/features/series-playback.md`). **Series intro** (Playback ▸ Series intro, Shift+X): mark where the opening starts and ends in one episode; Lanterna fingerprints that stretch of the selected audio track with `ffmpeg`, keeps it for the folder and looks for it in the other video files of the folder on a low-priority background thread, then offers it through the same Skip intro button and setting. The answer for each file is kept, so a later open costs nothing; "Forget the intro of this series" removes the mark. Same limits as Windows.
- **Media controls and sleep.** MPRIS on `org.mpris.MediaPlayer2.lanterna` through GIO's D-Bus API (no extra crates), and screen/suspend inhibitors through GTK (the portal in a sandbox) while a file plays (`docs/agent/features/platform-services.md`, `media-session.md`).
- **Local-only subtitle generation and translation**, as on Windows, with engines found beside the executable, on `PATH` or downloaded after confirmation; the Flatpak never downloads programs (Flathub forbids it) and does not bundle `llama-server`, so local translation is unavailable there (`docs/agent/features/speech-ui-linux.md`, `speech-generation.md`, `speech-translation.md`).
- **Casting** ports the Windows flow without the firewall parts; the SSDP search skips virtual and VPN interfaces (`docs/agent/features/cast-ui-linux.md`).
- **Interface language** is generated by `linux/build.rs` from `shared/i18n/` plus the few Linux-only keys in `linux/i18n/`; the build fails on a missing key (`docs/agent/features/i18n.md`).
- **Application ID** `io.github.franz_89.lanterna-player`: the repository `github.com/Franz-89/lanterna-player` in Flathub's form (the user name's hyphen becomes an underscore). It names the desktop file, icon, single instance, MPRIS and the Flatpak repository's ref, and must not change once users have it installed. It was `io.github.franz_89.Lanterna` before any Linux release; only the keyring cleanup still uses that name, because old keys were saved under its schema (`linux/src/speech/keyring.rs`).

## Control bar

- The bar is the Windows bar: one 60 px glass row (Previous, Play/Pause, Next, speaker with a slider that opens on hover or focus, elapsed time, seek, total time, subtitles, settings gear, Picture-in-Picture, optional Cast, full screen), drawn with the shared Material Symbols Rounded icons. Narrow windows hide controls in the Windows order. The audio window uses the same row, 660 px wide by default and 432 px at least.
- The volume slider goes to 130 %: the part above 100 % is amber, with a small gap at 100 % that the pointer snaps to. While casting, the slider is the TV's linear 0–100 %.
- The seek preview shows the thumbnail, the chapter name and the time. Linux also takes the YouTube keys of Windows (`C`, `0`–`9`, `,`/`.`, `<`/`>`).
- The buttons show "Name (key)" tooltips after 400 ms, and the elapsed and total times say which time a click shows. The settings gear opens a small panel above the bar's right end with Speed, Subtitles (tracks, load from file and, for a file without subtitles, their generation; the subtitles button opens this page then), Audio (more than one track) and Chapters (chaptered files); each opens a page with a Back row, and Esc steps back before it closes. Settings stay on Ctrl+, and the menus. The Subtitles page also has a Second subtitle row that opens a page of the other tracks (and "Also show the original" for a translation). The Sleep timer row opens a page of times, end of file, end of playlist and the action (pause, close, suspend, shut down; the last two only when logind says the PC can).

## Addresses, passthrough and statistics

- **Open an address.** Open ▸ Address… (Ctrl+L) asks for an HTTP or HTTPS address; Ctrl+V on the window or the empty screen opens a copied one at once, except while a text field has the keyboard. The clipboard is read asynchronously. Anything that is not HTTP(S) shows the same "enter a valid address" notice; a failed network open shows the connection notice and returns to the empty screen. Names, logs, the copied report and MPRIS never show credentials or the query. Addresses appear in recents and resume without thumbnails, and live streams get no seek previews. There is no link drag, as on Windows.
- **Passthrough.** A settings switch sends compressed audio to an HDMI or S/PDIF receiver. While the output is really negotiated as a bitstream (and not while casting) the volume slider, speaker button, volume keys, menu and MPRIS volume do nothing and say "Volume is controlled by the receiver". If the system or Flatpak libmpv has no S/PDIF muxer, mpv decodes the audio instead, no bitstream is negotiated and the volume keeps working, as on Windows. If no device takes the bitstream (a refusing output, a receiver that is unplugged), the file plays decoded after a few seconds, with the volume unlocked; the next file tries the receiver again. A mute that was on can always be turned off.
- **Statistics.** Video ▸ Statistics (Ctrl+I) opens a glass panel with the Windows rows in the same order, refreshed once per second only while it is open, with a Copy button and Esc to close. It stays open when the file changes and shows dashes until the new read arrives.

## File conversion

- **Open ▸ Convert…** and the "Convert…" button of the start screen open the panel of the Windows app: the same parts, texts, keys and order, drawn in the side slot, with every part and the list of failed files exposed to a screen reader.
- **Size.** Pictures and videos have a row of sizes under the quality: Original (the default), 4K, 1080p, 720p and Custom, whose − and + move over a list of sizes from 320 to 7680 px; the choice is remembered, one for pictures and one for videos. The size is the longest side of the picture as it is seen, proportions kept, and nothing is enlarged: a file already within it is converted as with Original. A larger one is made smaller also in its own format and at High, so such a video is encoded and not copied; a GIF of a video stays at most 480 wide, or less when the size asks. Formats with no quality have the row too, "Sound only" does not. A video whose colours cannot be scaled keeps its size, and so does Dolby Vision with no base where it is copied (elsewhere it is refused, as with Original); the panel says so before the start. A screen reader says the new longest side after a press of − or +.
- A batch goes on with the panel closed, keeps the PC from suspending and ends with a notice; closing the window during one asks first. Files dropped on the panel are added to its list.
- **Flatpak:** the sandbox only reads the host, so "beside the originals" is refused and the panel asks for a folder; the folder picked in the system dialog (the portal) is where the new files are written.
- **Outside the Flatpak** the system's `ffmpeg` does the work: what it cannot write is not offered, and without one nothing is.

## Phone remote control

- **Playback ▸ Phone remote control…** starts a session and opens a glass panel with the QR code of the pairing link, the link with a Copy button, the session code, and the connected phones with the Turn off button (same texts, order and states as Windows). The phone opens the page in its browser, with no app.
- Every start asks first (OK / Cancel; Cancel, Esc or a closed window leave nothing open): anyone with the link controls the player. Reopening the panel of a running session asks nothing. The session ends with Turn off or when the window closes; closing only the panel keeps it, and opening it again shows the same code. Every start has a new random code.
- Commands from the phone run on the main thread through the keyboard and bar paths (volume with the passthrough notice, next/previous, tracks, speed, full screen, the series skip button, the TV while casting), and are dropped while a file loads. State goes to the phone live, only while a phone is connected.
- No firewall prompt and no public-network warning, as for casting. The address is chosen at start: after a network change turn the remote off and on. The link uses the first private network of a usable interface (127.0.0.1 when there is none); a firewall zone that blocks the port is the user's to open. The Flatpak's `--share=network` is enough to listen.

## Insta360 previews

- **Full resolution offer.** Explicitly opening an Insta360 low-resolution preview (an `LRV_…` file) that has a complete original beside it (both lens files, or a two-track original) asks "Play the video at full resolution?" in an `adw::AlertDialog`: "Play at full resolution" is the default, "Keep the preview", Esc or closing the dialog keeps the preview. The same wording and rules as Windows. It is asked for every explicit open (file manager, command line, second instance, picker, drop, Recent files and Continue watching, MPRIS OpenUri); playlist steps, the slow-playback fallback and series advance never ask. Nothing is opened until the answer; the window behind takes no commands while the question is up, and a file opened meanwhile takes the question back, and the pointer and controls show while it is up. Closing the window with the question up opens nothing.

## Command line

- `lanterna convert …` (and the other words `lanterna --help` lists) runs with no window: the program leaves for the command before anything of GTK, so it works over ssh and with no display or session bus. A file that has such a name is opened as `./convert`. Code: `docs/agent/features/command-line.md`.
- **Flatpak:** the command is `flatpak run io.github.franz_89.lanterna-player convert …`, with the app's own settings, models and caches under `~/.var/app/`. It reads the whole computer but writes only in `Pictures/Lanterna` (choose it with `--out`) until the user gives it a folder: the command says so once, with the `flatpak override --user --filesystem=<folder>` line, and takes the sandbox's own `/tmp` for a folder it cannot write.

## Distribution (Flatpak)

- One sandboxed build for every distribution, in `linux/flatpak/`; CI builds it for x86_64 next to the native build, clippy and tests. Build steps: the README and `docs/agent/system/build-linux.md`.
- **Served from Lanterna's own signed Flatpak repository, not Flathub for now** (Flathub's policy forbids AI-generated manifests and submissions, and it rejects very young projects). The release workflow builds x86_64 and aarch64 on branch `stable` and signs the commits and the bundles with a dedicated GPG key (secret `FLATPAK_GPG_PRIVATE_KEY`, public key `linux/flatpak/lanterna-repo.gpg`); each bundle carries the repository's URL and key, so an app installed from the file also updates from the repository. `linux/flatpak/build-repo.sh` builds the repository from the release's bundles and `.github/workflows/pages.yml` serves it at `https://lanternaplayer.com/flatpak`, with `lanterna.flatpakrepo` and `lanterna-player.flatpakref` (`flatpak install --user https://lanternaplayer.com/flatpak/lanterna-player.flatpakref`).
- Permissions are the minimum that works: Wayland, fallback X11, DRI, PulseAudio, the MPRIS name, `~/Pictures/Lanterna`, read-only host files (the folder playlist and subtitle files next to a video need them; a portal file is a single document; an edited picture is saved through the save dialog, and Blender is not started) and network (casting and model downloads).
- **FFmpeg and mpv are built as modules**, because the GNOME runtime's FFmpeg has no H.264 or HEVC decoders and its `codecs-extra` extension cannot be built against. They are configured LGPL (mpv `-Dgpl=false`, FFmpeg without `--enable-gpl` or `--enable-nonfree`; FFmpeg's network input is limited to http, https, tcp, tls and crypto, with the runtime's GnuTLS and libxml2, plus the S/PDIF muxer for audio passthrough), the same licence choice as the Windows and Mac builds.
- **No software H.264 encoder in the Flatpak:** x264 is GPL and OpenH264 is not in the runtime, so converting a video for a TV needs VA-API; direct play and remux work everywhere.
- Not yet done: the Flathub submission (on hold, see above; screenshots still missing) and a run on a real Linux PC with native X11.

## HDR

- Not supported: HDR files play tone-mapped to SDR in both video paths (the app gives mpv an 8-bit framebuffer GTK treats as sRGB, and the core sets no HDR option).
- Real HDR output would need a float or 10-bit framebuffer tagged PQ/BT.2020 through GTK's colour-state API and Wayland colour management (GNOME 48 or later with HDR on, a GTK that enables it, a real HDR screen). None of this can be tested in the VM, so it is not built.

## Transcript of an audio file

The rules are shared (`docs/core-spec.md`). On Linux:

- The **Transcript** button of the audio bar, or the menu entry in the compact window, opens the panel under the player: the window grows downwards. Resizing the window resizes the panel; its height is remembered, except a tiled one. On Wayland the compositor places the window and may give it less height, and the panel takes what is there.
- A button of the panel opens the spoken language menu and "Translate…" opens the languages. Tab goes from the bar into the panel; arrows, Page, Home, End, Enter, Space and Esc work there. After a mouse click the keys stay with the player.
- **Save…** opens the system's dialog in the folder of the audio file. The extension of the name decides between plain text and SRT. In the Flatpak a file chosen through the portal is written in place.
- A screen reader reads the lines and buttons but cannot press them: use the keys. Copy always reports success, since the clipboard reports no failure.
- The Flatpak transcribes but cannot translate: it has no translation engine (see above). Code: `docs/agent/features/transcript-linux.md`.

## Pictures

The picture rules are shared (`docs/core-spec.md`). On Linux:

- Pinch on a touch screen or touchpad zooms at the pointer. A photo with a gain map stays SDR because there is no HDR output.
- JPEG XR is not offered (the extensions exist only on Windows).
- The `.desktop` file and the AppStream metadata list the MIME type of every picture extension (JPEG for `insp`, `mpo` and `jps`; `image/x-*` raw types for camera files). The list only offers Lanterna in "Open With": the file declares no default handler, so the user's choice is never changed. Extensions without a shared MIME type (`pam`, `jls`, `dpx`, `dcs`, `rwl`) are opened from "Open with" by name only.

## 3D models

The 3D model rules are shared (`docs/core-spec.md`). On Linux:

- Drawn with OpenGL or OpenGL ES, in the surface that shows the video.
- The `.desktop` file and the AppStream metadata list the MIME types of OBJ, STL, glTF, GLB and 3MF, only to offer Lanterna in "Open With". PLY, FBX and USD (`.usd`, `.usda`, `.usdc`, `.usdz`) have no shared MIME type, and Blender files are not listed on purpose (a desktop file cannot put Lanterna after Blender for `application/x-blender`): both are opened from "Open with" by name only.

## Rejected approaches

- **mpv's own Wayland output (`vo=dmabuf-wayland`).** It is the fastest, but GTK has no way to hand mpv a subsurface, so it cannot be used inside a GTK window.
- **`AdwPreferencesWindow` for settings and about.** The panels are drawn by hand like on Windows, to keep one design.
- **A software H.264 encoder in the Flatpak** (see above).
- **Anything that looks like a Windows port**: fake title-bar buttons, Windows menus, Direct2D concepts in the drawing code.

## Constraints and non-goals

- Everything Linux lives in `linux/`, with its own `[workspace]` and `Cargo.lock`; `core/` and the root `Cargo.toml` stay untouched unless unavoidable.
- Development happens in a UTM virtual machine on the Mac (Fedora aarch64, GNOME on Wayland; see the README). It has no hardware decoding and a virtual GPU, so its `--measure` numbers only compare versions with each other, and real performance (offload path, native X11, VA-API) is confirmed only on a real PC.
- Non-goals: KDE-specific integration, packages other than the Flatpak (.deb, .rpm), real HDR output.
- Verification: `cargo build`, `cargo test` and `cargo clippy --all-targets` in `linux/` with no warnings.
