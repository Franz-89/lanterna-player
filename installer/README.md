# Windows installer

Per-user installer built with [Inno Setup 6](https://jrsoftware.org/isinfo.php). It needs no administrator rights and installs to `%LOCALAPPDATA%\Programs\Lanterna`.

## Build

```powershell
powershell -File installer\build.ps1            # version from windows\Cargo.toml
powershell -File installer\build.ps1 -Version 0.1.1
```

The script builds `lanterna.exe` in release mode, checks that `libmpv-2.dll` is next to it and compiles `lanterna.iss` with `ISCC.exe`. Output: `installer\dist\Lanterna-Setup-<version>-x64.exe` (not versioned).

## What it registers

Everything goes under `HKCU` and is removed on uninstall:

- ProgID `Lanterna.VideoFile` with icon and `"<install dir>\lanterna.exe" "%1"` as the open command;
- `OpenWithProgids` entries for the video extensions listed in `core/src/playlist.rs`, so Lanterna appears in "Open with";
- `Software\Classes\Applications\lanterna.exe`, `Capabilities` and a `RegisteredApplications` value, so Lanterna appears in Windows Default Apps.

It never changes the user's default apps (`UserChoice`): the user chooses Lanterna in Settings.

The Start menu shortcut carries the AppUserModelID `Lanterna.Player`. The app sets the same ID at startup, so the taskbar and the "now playing" panel show "Lanterna".

## Upgrade and uninstall

- Installing a newer version over an existing one closes a running Lanterna and keeps the user's settings.
- Uninstall removes program files and registry entries. The interactive uninstaller asks whether to delete settings and history (`%APPDATA%\Lanterna`, `%LOCALAPPDATA%\Lanterna`); the default, and silent mode, keep them.

## Test

`installer\test-install.ps1` runs a silent install, launches the installed app with the registered command, upgrades over the running app and uninstalls. It checks files, shortcut, registry entries and that `UserChoice` stays unchanged, then leaves the machine clean.

## TODO

Code signing: until the installer and `lanterna.exe` are signed, Windows SmartScreen warns on first run.
