---
type: Agent Card
title: App lifecycle
description: How each app starts (player thread, first window, first file), receives files from the OS, keeps one instance, and saves state on quit and session end.
tags: [startup, lifecycle, single-instance, session-end, controller]
status: active
source_kind: agent-written
timestamp: 2026-12-20T12:56:51+01:00
covers: [windows/src/app/**, windows/src/app.rs, macos/Sources/Lanterna/app/**, macos/Tests/LanternaTests/app/**, linux/src/app/**, linux/src/app.rs, windows/src/main.rs, macos/Sources/Lanterna/main.swift, linux/src/main.rs]
src_hash: d88a2fc13fd0
---
PURPOSE: get the first frame on screen fast, then wire the player, open the file the user asked for, route later "open" requests to the one running instance, and persist settings, window frame and resume position however the app ends. Each platform's app object also holds the central state/controller that other features talk to.
ENTRY: Windows windows/src/main.rs (main, run) → windows/src/app.rs (App, with_app, defer) + windows/src/app/lifecycle.rs (App::new, init_ui, close_requested, end_session, save_settings), windows/src/app/single.rs (claim, send, decode), windows/src/app/integrations.rs; macOS macos/Sources/Lanterna/main.swift → app/Startup.swift, app/AppDelegate.swift (prepare, playerReady, shutdownPlayer, remember), app/AppDelegate+Open.swift (open), app/SessionEnd.swift; Linux linux/src/main.rs (main, show) → linux/src/app/startup.rs (Startup), app/session_end.rs, app/controller.rs (Controller), app/state.rs (Controls).
FLOW:
1. Start-up order (the player loads in parallel with the window). Windows: `timing::init`, AppUserModelID, args, `single::claim` (hand off and exit if another instance), libmpv loads on a background thread (`video::engine::start`), logging, `Settings::load`, interface language, then `run`: COM apartment, window classes, `initial_placement`, `create_windows`, `single::tag_window`, `boot_tx.send(BootParams)` (engine builds the player once the window exists), `App::new` + `app::install`, ShowWindow, `DragAcceptFiles`, `App::init_ui`, message loop. After the loop: `take()` the app and run `update::install_on_exit`.
2. macOS: `main.swift` parses args (`Geometry.parseArguments`), `Prewarm.start` (audio unit, VideoToolbox decoder warm-up on background threads), `Startup.begin(file:)` creates the player, attaches the renderer and opens the first file on a thread before the window exists, then `AppDelegate.prepare()` builds window + menu and `startup.whenReady` → `playerReady` on the main thread.
3. Linux: `main` strips `--measure`, resolves files (path wins over URI; Flatpak `portal::host_path`), `Startup::begin` spawns `lanterna-startup`, which waits for `window_painted` before loading libmpv and creating the player; `Controller` + `adw::Application` (HANDLES_OPEN) → `show`; files requested before the renderer is attached are kept (last request wins) and handed back by `renderer_attached`.
4. Opening from the OS: Windows initial shell/Explorer launch → `BootParams.files`, forwarded launches → `open_external_paths`, drops (`WM_DROPFILES`) → `open_paths`; macOS `application(_:open:)` (Finder, `open -a`, Dock drop) and DropView → `AppDelegate.open`; Linux `connect_open` / command line / second launch → `Startup::request_open`.
  Windows OS requests, picker and recent files share the engine's explicit-open path. An eligible LRV prompt opens once the main window is visible. Session end and normal close stop pending explicit opens even before engine readiness.
5. Quit/session end: see RULES.
DATA: settings file (core `Settings`: volume, window geometry, ui language) written by each app on close; resume position written by the core player as it stops; Windows audio width saved through the engine.
CONTRACT: Windows single instance: named mutex `Local\Lanterna.Instance.<profile hash>`, `WM_COPYDATA` (tag 0x4C4E5441, NUL-separated absolute paths) to the window of class `LanternaMain` found through a window property; empty selection = just come forward. Linux single instance: GApplication id (`APP_ID`), forwarded files arrive in the primary's `open`. macOS: LaunchServices keeps one process, files arrive through the delegate.
RULES:
- Start-up must not wait for integrations: Windows SMTC/taskbar (`App::schedule_integrations`), macOS recent list (`noteRecent`, 1 s later), Linux media controls + sleep inhibit (`start_desktop`) all start after the first frame.
- Close order: save settings (volume + `remember_geometry`) first, kill timers, hide window, stop cast/speech/previews, stop recent tracker, shut the engine (it saves the resume position, then stops mpv), destroy window. Windows `close_requested` has a 5 s watchdog (`ExitProcess`), Linux `session_end::arm_deadline` a 3 s `_exit`.
- Session end: Windows `WM_ENDSESSION` → `App::end_session` saves synchronously and waits ≤ 3 s for the worker (`ShutdownDone`, `RecentStopped`); `ENDSESSION_CLOSEAPP` (Restart Manager) also closes the window. `WM_QUERYENDSESSION` always allows. macOS `SessionEnd` saves on `willPowerOffNotification` and SIGTERM/SIGHUP/SIGINT (then `exit(128+signal)`), ⌘Q goes through `applicationWillTerminate`; `shutdownPlayer` is idempotent. Linux `session_end::install`: `query-end` only checkpoints (the user may cancel), the three signals run `end` once (`Guard`), close request saves normally.
- Only the primary instance persists anything; a forwarding Linux process does not install session-end handling.
- Opening a file that is refused (folder, vanished path) leaves what plays untouched and shows the error pill (macOS `openRefused`).
- A `--measure` run (all apps) saves nothing and no recent entry; Windows skips the single-instance claim.
GOTCHAS:
- Windows `App` is behind `with_app`: re-entrant calls return `Unavailable::Busy` and the work is deferred through flags (`defer(DEFER_SIZE|DEFER_CORE|DEFER_EXTERNAL|DEFER_CLOSE)`, `defer_end_session`). Never hold `&mut App` across a call that sends messages to the window.
- Windows `single::claim` waits ≤ 5 s for the other instance's window; if it never appears, the new process runs as primary without the mutex guard.
- Instances with different `--profile-dir` do not hand off to each other (key = hash of the profile).
- Windows GPU loss after resume: `on_display_or_power_change` redraws, `rebuild_ui` retries with 0.5 s doubling to 8 s.
- macOS `Startup.Ready.openError`: the player can be fine while the first file fails; `engineFailed` makes every later open show the engine error. `CommandArguments.swift` holds `Geometry` window-size helpers as well as `parseArguments` (used by window code).
- Linux: renderer must be released with the GL context current before the player stops; `connect_shutdown` order is cast, deadline, speech, previews, desktop, video, startup thread, controller. GTK ≥ 4.22 always registers with the session manager, no property needed.
- Linux `#![allow(dead_code)]` in controller.rs: it exposes more commands than the window uses.
- Windows app/ also holds the animation timer (`animation.rs`) and which-panel/redraw logic (`draw.rs`); Linux `controller/` splits bridge (core listener → main loop, only newest playback state kept), worker (commands queued off the main thread so mpv never blocks the UI), commands, settings, recent_files.
CHANGE: new startup step ⇒ keep it off the first-frame path; add to the platform's start file above and to the close order if it holds resources. New OS-open route ⇒ funnel into the platform's single open entry (Windows `open_external_paths`, macOS `AppDelegate.open`, Linux `Startup::request_open`). Verify: windows/src/app/*/tests.rs, linux/src/app/tests.rs + session_end/tests.rs, macos SessionEndTests/OpenRefusalTests; run with `--measure` to check start-up timing.
SEE: features/window-management, features/platform-services (sleep inhibit, logging, timing), features/media-session, features/dialogs, features/windows-updates, features/empty-state, system/architecture
