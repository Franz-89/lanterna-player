# Windows installer

Per-user installer built with [Inno Setup 6](https://jrsoftware.org/isinfo.php). It needs no administrator rights and installs to `%LOCALAPPDATA%\Programs\Lanterna`.

## Build

```powershell
powershell -File installer\build.ps1            # version from windows\Cargo.toml
powershell -File installer\build.ps1 -Version 0.1.1
```

The script builds `lanterna.exe` in release mode, checks that `libmpv-2.dll`, FFmpeg's DLLs (`avcodec-N.dll`, `avformat-N.dll`, `avutil-N.dll`, `avfilter-N.dll`, `swscale-N.dll`, `swresample-N.dll`) and `ffmpeg.exe` are next to it (they are copied from `vendor\libmpv\` into `target\release\` by `windows\build.rs`; and that `vendor\libmpv\licenses\README.txt` exists, otherwise it fails early) and compiles `lanterna.iss` with `ISCC.exe`. Output: `installer\dist\Lanterna-Setup-<version>-x64.exe` (not versioned).

## What it registers

Everything goes under `HKCU` and is removed on uninstall:

- ProgID `Lanterna.VideoFile` with icon and `"<install dir>\lanterna.exe" "%1"` as the open command;
- `OpenWithProgids` entries for the video extensions listed in `core/src/playlist.rs`, so Lanterna appears in "Open with";
- `Software\Classes\Applications\lanterna.exe`, `Capabilities` and a `RegisteredApplications` value, so Lanterna appears in Windows Default Apps.

It never changes the user's default apps (`UserChoice`): the user chooses Lanterna in Settings.

The Start menu shortcut carries the AppUserModelID `Lanterna.Player`. The app sets the same ID at startup, so the taskbar and the "now playing" panel show "Lanterna".

## Licences

libmpv is an LGPL build made by `windows/tools/build-libmpv.sh`. The installer ships:

- `{app}\libmpv-2.dll`, FFmpeg's DLLs and `ffmpeg.exe` (the DLL names carry FFmpeg's library version, so `lanterna.iss` installs them with wildcards): they must stay in the same folder as `lanterna.exe`;
- `{app}\licenses\` with the licence texts from `vendor\libmpv\licenses\` (`README.txt` lists every component, its version, licence and source URL);
- `{app}\THIRD-PARTY-NOTICES.txt` (`installer\THIRD-PARTY-NOTICES.txt`): components, how to replace `libmpv-2.dll` and the FFmpeg DLLs with other builds, and where the source and the build script are. The build script and its rebuild steps are published in the `libmpv` folder of the public [lanterna-player](https://github.com/Franz-89/lanterna-player/tree/HEAD/libmpv) repository; keep that copy in step with `windows/tools/build-libmpv.sh`.

Both are removed on uninstall. Never ship a GPL libmpv build.

## Upgrade and uninstall

- Installing a newer version over an existing one closes a running Lanterna and keeps the user's settings.
- Uninstall removes program files and registry entries. The interactive uninstaller asks whether to delete settings and history (`%APPDATA%\Lanterna`, `%LOCALAPPDATA%\Lanterna`); the default, and silent mode, keep them.

## Test

`installer\test-install.ps1` runs a silent install, launches the installed app with the registered command, upgrades over the running app and uninstalls. It checks files, shortcut, registry entries and that `UserChoice` stays unchanged, that the licence files are installed and removed again, then leaves the machine clean.

## TODO

Code signing: until the installer and `lanterna.exe` are signed, Windows SmartScreen warns on first run.
