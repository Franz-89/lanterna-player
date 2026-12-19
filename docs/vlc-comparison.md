# Lanterna, VLC and other players: feature comparison

- First version: December 17, 2026, with Lanterna 0.2.0.
- Updated December 18, 2026: Lanterna 0.7.1 (Windows app), status verified in the code.
- Compared with VLC 3.0.24, the latest stable version (September 22, 2026). VLC 4.0 has not been released yet: it exists only in nightly builds.
- New in this version: interesting features from other players (PotPlayer, MPC-HC and MPC-BE, mpv and mpv.net, SMPlayer, IINA, Infuse, Movist Pro, Plex, Jellyfin, Kodi, MX Player).

## At a glance

- Since December 17, Lanterna has closed almost all common-use gaps with VLC (sections 3.O–3.R of the plan): subtitle and audio delays remembered per file, recent files, subtitle size and background, repeat, A-B, shuffle, playlist panel, audio device, clearer dialogue, fill screen, rotation, automatic deinterlacing. It also has all 10 languages, casting to DLNA TVs with the interface, and locally generated subtitles.
- Almost everything VLC still does beyond that is long-tail functionality (discs, conversion, streaming, capture, extensions). The remaining gaps that matter: **subtitles downloaded from the internet, open a URL, two subtitles at once**, and Google Cast, already in the plan.
- The most interesting ideas come from other players, because VLC does not have them: **skip intro, next episode with a countdown, sleep timer, automatic subtitle synchronization with audio, dual subtitles with translation, technical statistics**. Almost all are low-cost with libmpv or reuse components Lanterna already has (whisper, `ffmpeg.exe`, cast HTTP server).

## How the features were selected

- **Usage:** how likely an average user is to use the feature at least once a month. There is no public data on player feature usage: the ratings are estimates based on reviews, forums, user requests, and which players have copied the feature.
- **Cost:** *low* = an option or filter already in libmpv, or a component Lanterna already has; *medium* = a new panel or logic; *high* = external dependencies, online services, models, or accounts.
- **Weight:** exclude anything that adds megabytes to the installer, advanced settings, or ongoing maintenance, in line with the README non-goals.

## Comparison with VLC by category

Legend: ✅ present, 🟡 partial or in development, ❌ absent. "Novità" indicates features added after December 17.

| Feature | VLC 3.0.24 | Lanterna 0.7.1 | Usage (estimate) |
|---|---|---|---|
| **Playback** | | | |
| Formats, hardware decoding, HDR with tone mapping | ✅ | ✅ libplacebo | high |
| Dolby Vision (profile 5) | ❌ incorrect colors | 🟡 libdovi included, not verified on a real file | low |
| Speed, frame by frame, chapters | ✅ | ✅ | high |
| Resume from the previous position | ✅ asks "continuare?" | ✅ automatic, with the file's delays and tracks | high |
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
| Above the control bar | ❌ | ✅ | medium |
| Generated locally from audio with AI | ❌ only a 2025 demo | ✅ new (whisper on the GPU) | — |
| Translated | ❌ | ✅ new: manually, with a local server or an OpenAI-compatible service; automatic planned (3.U) | — |
| Downloaded from the internet (OpenSubtitles) | 🟡 VLSub extension | ❌ | medium |
| Two subtitles at once | ❌ | ❌ | low |
| **Video** | | | |
| Aspect ratio, snapshot | ✅ | ✅ | medium |
| Fill screen | ✅ | ✅ new (Z) | medium |
| Rotation | ✅ | ✅ new, remembered per file | low |
| Deinterlacing | ✅ | ✅ new, automatic | low |
| Brightness, contrast, effects | ✅ | ❌ by choice | low |
| 360° and 180° video | ✅ | ✅ with inertia and compass | low |
| Progress bar preview | ❌ (coming in 4.0) | ✅ | high |
| **Window and system** | | | |
| Full screen, always on top | ✅ | ✅ | high |
| Picture-in-Picture | ❌ | ✅ | medium |
| Key list | 🟡 in settings | ✅ new (F1) | medium |
| Customizable keys, mouse gestures | ✅ | ❌ by choice | low |
| Interface languages | ✅ many | ✅ new: 10 | high |
| Installation without administrator rights, silent updates | ❌ | ✅ with "Controlla ora" | high |
| **Network and TV** | | | |
| Open a URL (http, https, HLS) | ✅ | ❌ | medium |
| YouTube and other sites | ❌ script removed in 3.0.24 | ❌ | medium |
| SMB, NFS, UPnP network folders | ✅ | 🟡 only `\\server\…` paths | low |
| DLNA TVs | ❌ (only in 4.0) | ✅ new: button, list, GPU conversion, subtitles | medium |
| Chromecast | ✅ | 🟡 planned (3.N) | medium |
| **VLC's long tail** | | | |
| Discs, conversion, streaming, recording, capture, extensions, skins, web interface | ✅ | ❌ by choice | low |

## What VLC still does beyond Lanterna

- To consider:
  - **Subtitles downloaded from the internet.** Almost all competing players have them (SMPlayer, PotPlayer, GOM, KMPlayer, IINA, Infuse, MX Player). This fits well with what Lanterna already has: first files next to the video, then an online search, and only if nothing is found, generation with whisper.
  - **Open a URL** (paste a link into the window): libmpv already supports it; the cost is an input field. Excluded on December 17 "per ora".
  - **Two subtitles at once:** VLC does not have this, but other players do (see the ideas below).
  - **Passthrough** to a receiver: few users need it, but for them it is essential; in libmpv it is an option (`audio-spdif`). One setting.
- Already in the plan: Google Cast (3.N).
- Do not implement: equalizer and effects, customizable keys, mouse gestures, library, bookmarks, go to a time, network folders, editable queue, discs, and the entire long tail. They remain rarely used or conflict with the non-goals.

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
- **Two subtitles at once.** A second track above the first (`secondary-sid` in libmpv). With the translation Lanterna already has, this becomes "originale + traduzione": useful for language learners, and no other widely used player does it on its own.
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

- **Startup:** about 180 ms from double-click to first frame, even with 4K HDR.
- **Resume without prompting**, with the file's delays, tracks, and rotation; rules to avoid resuming at the beginning or end; audio only from 20 minutes onward (audiobooks).
- **Well-chosen automatic tracks:** preferred languages taken from Windows, subtitles only if forced or if the audio is in another language.
- **Locally generated subtitles** with whisper on the GPU, and **translated** with a local model or an OpenAI-compatible service. VLC demonstrated them in 2025 and has not released them yet.
- **DLNA TVs** with GPU conversion and subtitles, which VLC for Windows does not support.
- **Subtitles above the control bar**, including ASS.
- **Thumbnail preview on the bar**, with chapter markers; A-B segment visible on the bar.
- **Image quality:** `gpu-next` with libplacebo, HDR with SDR white aligned to Windows; Dolby Vision profile 5 expected with correct colors, pending verification.
- **Picture-in-Picture**, absent from VLC for desktop.
- **360° video** with inertia, compass, and automatic detection.
- **Music and audiobooks:** compact window with cover art, Windows "In riproduzione" panel.
- **Installation and updates:** no administrator rights, verified silent update, "Controlla ora", file associations offered rather than imposed.
- **Organized interface:** all new features are in their relevant submenus, every change shows an on-screen message, F1 lists the keys.
- **Accessibility** for custom-drawn controls through UI Automation.

## Notes and uncertainties

- Usage estimates do not come from measured data. For several ideas from other players (timer, remote control, statistics, bookmarks), popularity is inferred from the fact that many players have them, not from surveys.
- Lanterna's status comes from reading the code, not testing the app: "presente" means the code exists.
- VLC 4.0's new features (new interface, library, bar previews, DLNA, AirPlay) will reduce some of Lanterna's advantages when it is released; the date has not been announced.
- VLC sources: [features](https://www.videolan.org/vlc/features.html), [3.0.0 notes](https://www.videolan.org/vlc/releases/3.0.0.html), [3.0.24 notes](https://www.videolan.org/vlc/releases/3.0.24.html), [AI subtitles](https://www.tomshardware.com/software/vlc-demoes-ai-generated-subtitles-as-it-hits-new-milestone-of-6-billion-downloads), [planned 4.0 features](https://itsfoss.com/news/vlc-4-features/) (2021 article).
- Sources on other players:
  - skip intro: [Infuse 8.4](https://firecore.com/blog/infuse-84-extras-intros-and-favorites), [Plex](https://support.plex.tv/articles/skip-content/), [Intro Skipper for Jellyfin](https://github.com/jeor/intro-skipper), [Jellyfin user questions](https://forum.jellyfin.org/t-intro-skipper-questions);
  - next episode: [Kodi Up Next](https://forum.kodi.tv/printthread.php?tid=336747), [Emby user request](https://emby.media/community/topic/21943-netflix-style-next-up-notifications);
  - subtitles: [automatic synchronization in mpv](https://github.com/dyphire/autosubsync-mpv), [subtitle providers in IINA](https://docs.iina.io/pages/subtitle-providers), [SMPlayer and OpenSubtitles](https://www.softpedia.com/progChangelog/SMPlayer-Changelog-68718.html), [dual subtitles in LLPlayer](https://github.com/umlx5h/LLPlayer);
  - other players: [Movist Pro](https://setapp.com/apps/movist-pro), [MX Player](https://www.techspot.com/downloads/6678-mx-player-for-android.html), [PotPlayer](https://www.softpedia.com/reviews/windows/PotPlayer-Review-441465.shtml), [mpv upscaling shader comparison](https://artoriuz.github.io/blog/mpv_upscaling.html), [RTX Video Super Resolution in VLC](https://www.ghacks.net/2023/04/14/vlc-media-player-adds-nvidia-rtx-video-super-resolution-support/).