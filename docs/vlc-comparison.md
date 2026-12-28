# Lanterna, VLC and other players: feature comparison

- First version: December 17, 2026, with Lanterna 0.2.0.
- Updated December 18, 2026: Lanterna 0.7.1 (Windows app), status verified in the code.
- Fact check of December 19, 2026, against VLC 3.0.24 (latest stable, released September 22, 2026) and the VLC 4 nightly builds. VLC 4.0 has not been released: it exists only in nightly builds, so its features are marked as such. Claims about VLC come from VideoLAN's manual, source and changelogs; sources are listed at the end.
- Updated December 26, 2026: file conversion, new in Lanterna 1.1.0; the VLC side was not checked again.
- Updated December 27, 2026: the size of converted videos and pictures, new in Lanterna 1.2.0; the VLC side was not checked again.
- Updated December 28, 2026: the commands in a terminal, new in Lanterna 1.3.0; for VLC only the [manual page on converting from a terminal](https://docs.videolan.me/vlc-user/desktop/3.0/en/advanced/transcode/transcode_and_save.html) and the [list of its options](https://wiki.videolan.org/VLC_command-line_help/) were read.
- New in this version: interesting features from other players (PotPlayer, MPC-HC and MPC-BE, mpv and mpv.net, SMPlayer, IINA, Infuse, Movist Pro, Plex, Jellyfin, Kodi, MX Player).

## At a glance

- Since December 17, Lanterna has closed almost all common-use gaps with VLC (sections 3.O–3.R of the plan): subtitle and audio delays remembered per file, recent files, subtitle size and background, repeat, A-B, shuffle, playlist panel, audio device, clearer dialogue, fill screen, rotation, automatic deinterlacing. It also has all 10 languages, casting to DLNA TVs with the interface, and locally generated subtitles.
- Almost everything VLC still does beyond that is long-tail functionality (discs, streaming, capture, extensions). The remaining gaps that matter: **subtitles downloaded from the internet, open a URL, two subtitles at once**, and Google Cast, already in the plan.
- The most interesting ideas come from other players rather than VLC: **skip intro, next episode with a countdown, sleep timer, automatic subtitle synchronization with audio, dual subtitles with translation, technical statistics**. Almost all are low-cost with libmpv or reuse components Lanterna already has (whisper, `ffmpeg.exe`, cast HTTP server).

## How the features were selected

- **Usage:** how likely an average user is to use the feature at least once a month. There is no public data on player feature usage: the ratings are estimates based on reviews, forums, user requests, and which players have copied the feature.
- **Cost:** *low* = an option or filter already in libmpv, or a component Lanterna already has; *medium* = a new panel or logic; *high* = external dependencies, online services, models, or accounts.
- **Weight:** exclude anything that adds megabytes to the installer, advanced settings, or ongoing maintenance, in line with the README non-goals.

## Comparison with VLC by category

Legend: ✅ present, 🟡 partial or in development, ❌ absent. "Novità" indicates features added after December 17.

| Feature | VLC 3.0.24 | Lanterna 0.7.1 (later versions where a row says so) | Usage (estimate) |
|---|---|---|---|
| **Playback** | | | |
| Formats, hardware decoding, HDR with tone mapping | ✅ | ✅ libplacebo | high |
| Dolby Vision (profile 5) | ❌ incorrect colors | 🟡 libdovi included, not verified on a real file | low |
| Speed, frame by frame, chapters | ✅ | ✅ | high |
| Resume from the previous position | ✅ setting: Never, Ask or Always | ✅ automatic by default, with the file's delays and tracks | high |
| Repeat file or folder | ✅ | ✅ new (Ctrl+R) | medium |
| A-B repeat | ✅ | ✅ new (B, segment on the bar) | low |
| Shuffle | ✅ | ✅ new | low |
| Go to a specific time | ✅ Ctrl+T | ❌ excluded by choice | low |
| Bookmarks within the file | ✅ | ❌ | low |
| **Playlist and collection** | | | |
| Multiple dragged or selected files → playlist | ✅ | ✅ new | medium |
| Playlist panel | ✅ editable, queue | 🟡 new: list and jump, no reordering | medium |
| Recent files | ✅ | ✅ new, with "Continua a guardare" | high |
| Media library | 🟡 simple | ❌ by choice | low |
| **Audio** | | | |
| Tracks, automatic selection by language | 🟡 preferred language | ✅ | high |
| Audio delay | ✅ | ✅ new, remembered per file | medium |
| Output device | ✅ | ✅ new | medium |
| Clearer dialogue, compressor | 🟡 hidden in settings | ✅ new (D) | medium |
| Equalizer, spatializer | ✅ | ❌ | low |
| Passthrough (Dolby/DTS to receiver) | ✅ | ❌ | low |
| Volume above 100% | ✅ up to 200% | ✅ up to 130% | medium |
| **Subtitles** | | | |
| Automatic and manual loading | ✅ | ✅ | high |
| Delay | ✅ | ✅ new, remembered per file | high |
| Size and background | ✅ | ✅ new, with "mantieni lo stile" for ASS | medium |
| Above the control bar | 🟡 configurable margin and position hotkeys | ✅ moves automatically as the controls appear | medium |
| Generated locally from audio with AI | ❌ stock: only a 2025 demo; 🟡 third-party add-ons (VLC-Whisper, VLCaption) | ✅ new (whisper on the GPU) | — |
| Translated | ❌ stock; 🟡 third-party add-ons | ✅ new: manually, with a local server or an OpenAI-compatible service; automatic planned (3.U) | — |
| Downloaded from the internet (OpenSubtitles) | 🟡 VLSub extension | ❌ | medium |
| Two subtitles at once | 🟡 VLC 4 nightly only | ❌ | low |
| **Video** | | | |
| Aspect ratio, snapshot | ✅ | ✅ | medium |
| Fill screen | ✅ | ✅ new (Z) | medium |
| Rotation | ✅ | ✅ new, remembered per file | low |
| Deinterlacing | ✅ | ✅ new, automatic | low |
| Brightness, contrast, effects | ✅ | ❌ by choice | low |
| 360° and 180° video | ✅ viewpoint controls | ✅ with inertia and compass | low |
| Progress bar preview | 🟡 time and chapter titles; thumbnails only through a third-party helper, not confirmed in stock VLC 4 | ✅ | high |
| **Window and system** | | | |
| Full screen, always on top | ✅ | ✅ | high |
| Picture-in-Picture | 🟡 minimal interface and Always on Top approximate it; native macOS PiP in VLC 4 | ✅ | medium |
| Key list | 🟡 in settings | ✅ new (F1) | medium |
| Customizable keys, mouse gestures | ✅ | ❌ by choice | low |
| Interface languages | ✅ many | ✅ new: 10 | high |
| Installation without administrator rights, silent updates | 🟡 portable ZIP, update notifications with verified downloads | ✅ per-user install, silent update on exit, "Controlla ora" | high |
| **Network and TV** | | | |
| Open a URL (http, https, HLS) | ✅ | ❌ | medium |
| YouTube and other sites | ❌ script removed in 3.0.24 | ❌ | medium |
| SMB, NFS, UPnP network folders | ✅ | 🟡 only `\\server\…` paths | low |
| DLNA TVs | 🟡 VLC 3 browses UPnP servers and can stream and transcode by hand; renderer discovery and output only in VLC 4 | ✅ new: button, list, GPU conversion, subtitles | medium |
| Chromecast | ✅ | 🟡 planned (3.N) | medium |
| **VLC's long tail** | | | |
| Conversion of video and audio files | ✅ | ✅ new in 1.1.0: a format and a quality, many files at once, no advanced settings; pictures too; a size for videos and pictures since 1.2.0 | low |
| Commands in a terminal | ✅ plays, streams and converts, with many options | ✅ new in 1.3.0: `convert`, `info`, `subtitles`, `transcribe`, with no window; few options | low |
| Discs, streaming, recording, capture, extensions, skins, web interface | ✅ | ❌ by choice | low |

## What VLC still does beyond Lanterna

- To consider:
  - **Subtitles downloaded from the internet.** Almost all competing players have them (SMPlayer, PotPlayer, GOM, KMPlayer, IINA, Infuse, MX Player). This fits well with what Lanterna already has: first files next to the video, then an online search, and only if nothing is found, generation with whisper.
  - **Open a URL** (paste a link into the window): libmpv already supports it; the cost is an input field. Excluded on December 17 "per ora".
  - **Two subtitles at once:** VLC 4 nightly has a secondary subtitle, and other players do too (see the ideas below). Stock VLC 3.0.24 does not.
  - **Passthrough** to a receiver: few users need it, but for them it is essential; in libmpv it is an option (`audio-spdif`). One setting.
- Already in the plan: Google Cast (3.N).
- Do not implement: equalizer and effects, customizable keys, mouse gestures, library, bookmarks, go to a time, network folders, editable queue, discs, and the rest of the long tail. They remain rarely used or conflict with the non-goals.

## Ideas from other players

| Idea | Who has it | Usage (estimate) | Cost for Lanterna |
|---|---|---|---|
| Skip intro, recap, and end credits | Plex, Jellyfin, Infuse 8.4, Kodi, IINA (extension), mpv (script) | high for series | low using chapters; high with audio fingerprinting |
| Next episode with countdown | Netflix, YouTube, Kodi (Up Next), Plex, Jellyfin, Emby | high for series | low |
| Episode recognition (S01E02) in the folder | Movist Pro, Infuse, Plex | medium | low |
| Sleep timer and end-of-playback action | MPC-HC/BE, PotPlayer, SMPlayer, MX Player | medium | low |
| Automatic subtitle synchronization with audio | mpv (autosubsync with alass or ffsubsync) | medium | medium, but reuses whisper |
| Two subtitles at once (original + translation) | Movist Pro, LLPlayer, asbplayer, mpv-android | low, high for language learners | low |
| Technical video statistics | mpv, PotPlayer, MPC | low, useful for issue reports | low |
| Remembered speed | mpvKt, YouTube | medium for lectures and podcasts | low |
| Sharper image (upscaling shaders) | mpv/mpv.net (FSRCNNX, Anime4K), PotPlayer | medium | low, but loads the GPU |
| RTX Video Super Resolution | VLC, MPC with MPC Video Renderer | medium with NVIDIA GPU | needs verification in libmpv |
| Phone remote control (web page + QR code) | MPC-HC/BE, Kodi, SMPlayer | medium for users who connect a PC to a TV | medium, reuses the cast HTTP server |
| Save a clip or GIF from the A-B segment | mpv (script), PotPlayer | low | medium, reuses `ffmpeg.exe` |
| Bookmarks with thumbnails | PotPlayer, MPC | low | medium |
| Movie posters and metadata (TMDB) | Infuse, Plex, Jellyfin, Kodi | medium | medium, sends file names to third parties |
| Dictionary by clicking a subtitle word | IINA (extension), Memento, Yomipv | low | high |
| Automatic display refresh rate switching (24 Hz) | MPC, PotPlayer, Kodi | low | high |
| Trakt, JavaScript extensions, 60 fps motion smoothing (SVP) | Infuse, IINA, PotPlayer | low | high |

## Proposal

December 18, 2026 decisions in the work plan (`docs/plans/lanterna-plan.md`, sections 3.V–3.Z): all recommendations below; among the gaps with VLC, internet subtitles, open a URL, and passthrough; among the items to evaluate, automatic subtitle synchronization and a sharper image, both requiring a study first, and phone remote control.

### Recommended: widely used or highly distinctive, low cost

- **Skip intro and end credits.** A "Salta intro" button above the video when playback is inside a chapter named intro, opening, sigla, recap, riassunto, credits, ending, or titoli di coda; optionally skip automatically after a short delay ("chiedi" by default, as Jellyfin users recommend). Second phase, for files without chapters: "Segna l'intro" once and Lanterna looks for it in the other episodes in the folder; audio matching (like Jellyfin's Intro Skipper) is more expensive and needs to be tested first.
- **Next episode.** In the final seconds, or at the start of the end credits chapter, show a "Prossimo: S01E04 tra 10 s" card with a thumbnail, Annulla, and Riproduci ora. Lanterna already has the folder playlist: this only needs an interface. It also helps prevent the next episode from starting while the user is asleep (see timer).
- **Episode recognition.** Read S01E02, 1x02, and "Episodio 2" from names to sort the folder and show the season and episode in the playlist panel and next-episode card. This is the foundation for the two ideas above.
- **Sleep timer.** Pause after 15, 30, or 60 minutes or at the end of the episode; at the end of the playlist, also close, suspend, or shut down the PC, with a cancellable 30-second countdown. An item in the Riproduzione menu.
- **Two subtitles at once.** A second track above the first (`secondary-sid` in libmpv). With the translation Lanterna already has, this becomes "originale + traduzione": useful for language learners, and few widely used players do it out of the box.
- **Remembered speed.** For people who watch lectures and podcasts at 1.5×: speed persists between files in the same folder, or is remembered per file like delays. Check first: libmpv usually maintains speed when changing files, so only persistence after closing may be missing.
- **Technical statistics** (codec, resolution, HDR, bitrate, dropped frames, hardware decoding) with a key and no menu item: libmpv already has the `stats` script. Also useful for people reporting a problem.

### To evaluate: useful but with additional cost

- **Automatic subtitle synchronization.** Fixes drifting subtitles (23.976 versus 25 frames per second), not just a fixed delay. Two approaches: alass (Rust program, GPL-3.0 license, compatible with Lanterna's) or align the file with the speech timings whisper already recognizes, without new dependencies. Test before deciding.
- **Subtitles from the internet** (OpenSubtitles by file fingerprint): API with a key, daily limits, and a user account.
- **Sharper image:** a switch with a few profiles (film, animation) that loads upscaling shaders in libplacebo; enable only on suitable GPUs and test with 720p and 1080p files on a 4K screen. Shader licenses need verification.
- **RTX Video Super Resolution:** excluded on December 18 because there is no NVIDIA GPU available for testing.
- **Phone remote control:** local web page with a QR code, reusing the cast HTTP server and firewall rule.
- **Save clip or GIF from the A-B segment:** reuses the included `ffmpeg.exe`; stream copy without re-encoding for clips.
- **Open a URL** and **passthrough** (see above).

### Do not implement

- Posters and metadata from TMDB, Trakt: they send file names to third parties and move Lanterna toward a media center.
- User extensions or scripts: security and support concerns, against "pochi comandi".
- Subtitle dictionary: small audience, high cost; reconsider only after dual subtitles.
- Display refresh rate switching, SVP-style 60 fps motion smoothing, bookmarks: few users.
- Trackpad gestures and pinch to zoom: useful, but for the macOS app (Phase 4), not Windows.

## What Lanterna does beyond VLC

Each item is checked against VLC 3.0.24 and the VLC 4 nightly builds (December 19, 2026). Only what is really different is listed.

- **Camera footage:** raw Insta360 `.insv` and DJI `.osv` files play as stitched 360° video using the camera's calibration, and the horizon is leveled from motion data on supported Insta360 models. VLC has no matching built-in workflow: it needs external stitching tools and manual rotation.
- **Built-in subtitle generation and translation:** whisper on the GPU and local or OpenAI-compatible translation, from Lanterna's own menus. VLC showed a demo in January 2025, and the official work is still a draft. VLC users can add third-party tools (VLC-Whisper, VLCaption, vlc-ai-subs), so the difference is that it is built in, not that it is possible.
- **Seek bar previews:** frame thumbnails with time and chapter ticks. VLC 3 shows time and chapter titles only; thumbnails need a separate Windows helper, and stock VLC 4 previews are not confirmed.
- **DLNA TVs as one workflow:** a button, a list of TVs, GPU conversion and subtitle handling. VLC 3 can browse UPnP servers and stream or transcode by hand; VLC 4 adds renderer output. The comparison holds against stock VLC 3.0.24.
- **Automatic resume and track rules:** thumbnail-based "Continue Watching", per-file delays and rotation, rules to avoid resuming at the beginning or end, audio only from 20 minutes (audiobooks), and subtitles only if forced or if the audio is in another language. VLC also resumes (Never, Ask or Always) and has language preferences; the difference is the defaults and the audio-aware subtitle rules.
- **Subtitles above the controls:** moved automatically as the bar appears, with an exception for explicitly positioned ASS cues. VLC has a configurable margin and position hotkeys.
- **Picture-in-Picture:** one compact-window toggle. VLC 3 can approximate it with its minimal interface and Always on Top; VLC 4 lists native macOS PiP.
- **360° interface:** inertial dragging and an orientation and reset widget. VLC already plays tagged 360° video with viewpoint controls.
- **Windows install and updates:** per-user install, verified background download and silent installation on exit. VLC has update notifications with verified downloads and a portable ZIP.
- **Compact audio view, dialogue control and F1 shortcut overlay:** automatic audio layout, one dialogue control and an overlay with the keys. VLC has album art, a minimal mode, a compressor and configurable hotkeys.
- **Startup speed:** in the project's own Windows 10 benchmark against VLC 3.0.24, median time to first frame is 518 vs 674 ms (1080p H.264) and 722 vs 953 ms (4K HDR10 HEVC), over nine runs on one PC. This is not a general speed claim.
- **Local speech processing and screen-reader support** can be described as Lanterna features, but not as exclusive: VLC plays offline, has a dark palette and accessible controls.
- **Not claimed:** a general image-quality advantage from HDR, hardware decoding or libplacebo. VLC 3 already has hardware acceleration, Direct3D 11 HDR10 and libplacebo tone mapping, and VLC 4 adds Vulkan/libplacebo. Dolby Vision profile 5 correctness is pending verification.

## Where VLC is ahead

- **Discs and capture:** DVD, Blu-ray, Audio CD and VCD/SVCD playback, capture devices, desktop recording.
- **Network input:** opens network URLs and streams, browses NAS and UPnP sources, and sends to Chromecast. VLC 3.0.24 removed its bundled YouTube script, so generic URLs are the real strength.
- **Streaming:** stream output and VLM for multiple streams. File conversion is in both players; Lanterna offers only a format, a quality and, for videos and pictures, a smaller size, with no codec, bitrate or frame rate settings, and does not cut or join files.
- **Queue and navigation tools:** playlist files, editable and saveable queues, bookmarks, jump to a time, codec information.
- **Audio and video controls:** 10-band equalizer, spatializer, HDMI passthrough, arbitrary rotation, more picture filters.
- **Extensions and control:** Lua extensions, skins, customizable hotkeys, mouse gestures, web interface. The VLSub extension searches OpenSubtitles, with results depending on the service.
- **Secondary subtitle:** in VLC 4 nightly builds (not stable). Third-party VLC-Whisper shows original and translated captions on separate lines.
- **Platform reach:** Windows x86, x64 and ARM64, plus mobile builds.

## Notes and uncertainties

- Usage estimates do not come from measured data. For several ideas from other players (timer, remote control, statistics, bookmarks), popularity is inferred from the fact that many players have them, not from surveys.
- Lanterna's status comes from reading the code, not testing the app: "presente" means the code exists.
- VLC 4.0's new features (new interface, library, secondary subtitle, DLNA renderer output, native macOS PiP, Vulkan/libplacebo) will reduce some of Lanterna's advantages when it is released; the date has not been announced.
- The startup figures come from the project's own benchmark, with no raw run data available in the repository.
- VLC sources checked on December 19, 2026: [stable downloads](https://get.videolan.org/vlc/), [3.0.24 archive](https://download.videolan.org/pub/videolan/vlc/3.0.24/), [3.0.x changelog](https://raw.githubusercontent.com/videolan/vlc/3.0.x/NEWS), [VLC 4 changelog](https://raw.githubusercontent.com/videolan/vlc/master/NEWS), [nightly builds](https://nightlies.videolan.org/), [desktop manual: media](https://docs.videolan.me/vlc-user/desktop/3.0/en/basic/media.html), [transcoding](https://docs.videolan.me/vlc-user/desktop/3.0/en/advanced/transcode/transcode_introduction.html), [effects](https://docs.videolan.me/vlc-user/desktop/3.0/en/basic/settings/adjustmentsandeffects.html), [extensions](https://docs.videolan.me/vlc-user/desktop/3.0/en/addons/extensions.html), [resume and Qt settings](https://raw.githubusercontent.com/videolan/vlc/3.0.x/modules/gui/qt/qt.cpp), [language preferences and subtitle margin](https://raw.githubusercontent.com/videolan/vlc/3.0.x/src/libvlc-module.c), [VLC 4 subtitle options](https://raw.githubusercontent.com/videolan/vlc/master/src/libvlc-module.c), [VLC 3 seek slider](https://raw.githubusercontent.com/videolan/vlc/3.0.x/modules/gui/qt/util/input_slider.cpp), [VLC 360° design (FOSDEM 2019)](https://archive.fosdem.org/2019/schedule/event/media_vlc/attachments/slides/3355/export/events/attachments/media_vlc/slides/3355/VLC_40_Slides.pdf), [VLC 3.0.24 portable ZIP](https://get.videolan.org/vlc/last/win64/vlc-3.0.24-win64.zip), [VLSub](https://github.com/videolan/vlc/blob/3.0.x/share/lua/extensions/VLSub.lua), [Companion for VLC](https://github.com/Theriderpak/CompanionForVLC), [AI subtitles demo](https://twitter.com/videolan/status/1877072497146781946), [speech-to-text draft](https://code.videolan.org/videolan/vlc/-/merge_requests/5155), [VLC-Whisper](https://github.com/rzv04/vlc-whisper), [VLCaption](https://github.com/WT-MM/VLCaption), [vlc-ai-subs](https://github.com/voidrlm/vlc-ai-subs), [insta360-cli-utils](https://github.com/syncom/insta360-cli-utils). Older sources: [features](https://www.videolan.org/vlc/features.html), [3.0.0 notes](https://www.videolan.org/vlc/releases/3.0.0.html), [3.0.24 notes](https://www.videolan.org/vlc/releases/3.0.24.html), [AI subtitles](https://www.tomshardware.com/software/vlc-demoes-ai-generated-subtitles-as-it-hits-new-milestone-of-6-billion-downloads), [planned 4.0 features](https://itsfoss.com/news/vlc-4-features/) (2021 article).
- Sources on other players:
  - skip intro: [Infuse 8.4](https://firecore.com/blog/infuse-84-extras-intros-and-favorites), [Plex](https://support.plex.tv/articles/skip-content/), [Intro Skipper for Jellyfin](https://github.com/jeor/intro-skipper), [Jellyfin user questions](https://forum.jellyfin.org/t-intro-skipper-questions);
  - next episode: [Kodi Up Next](https://forum.kodi.tv/printthread.php?tid=336747), [Emby user request](https://emby.media/community/topic/21943-netflix-style-next-up-notifications);
  - subtitles: [automatic synchronization in mpv](https://github.com/dyphire/autosubsync-mpv), [subtitle providers in IINA](https://docs.iina.io/pages/subtitle-providers), [SMPlayer and OpenSubtitles](https://www.softpedia.com/progChangelog/SMPlayer-Changelog-68718.html), [dual subtitles in LLPlayer](https://github.com/umlx5h/LLPlayer);
  - other players: [Movist Pro](https://setapp.com/apps/movist-pro), [MX Player](https://www.techspot.com/downloads/6678-mx-player-for-android.html), [PotPlayer](https://www.softpedia.com/reviews/windows/PotPlayer-Review-441465.shtml), [mpv upscaling shader comparison](https://artoriuz.github.io/blog/mpv_upscaling.html), [RTX Video Super Resolution in VLC](https://www.ghacks.net/2023/04/14/vlc-media-player-adds-nvidia-rtx-video-super-resolution-support/).