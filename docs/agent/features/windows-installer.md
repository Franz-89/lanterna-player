---
type: Agent Card
title: Windows installer
description: Per-user Rust installer and uninstaller of the Windows player: payload format, build scripts, downgrade rule, file associations.
tags: [windows, installer, release]
status: active
source_kind: agent-written
timestamp: 2026-12-19T15:45:35+01:00
covers: [windows/setup/**, windows/installer/**, windows/src/platform/associations.rs, windows/src/platform/associations/**]
src_hash: 5440d7bec52c
---
PURPOSE: ship the Windows player as one self-contained per-user setup (no administrator rights, no third-party installer tool) that installs, upgrades, migrates from the old Inno Setup 0.2.0 layout and uninstalls cleanly, and registers Lanterna for the media file types. Windows only.
ENTRY: crate windows/setup (`lanterna-setup`) with three binaries
- windows/setup/src/bin/setup.rs: `lanterna-setup.exe`, payload embedded (`LANTERNA_EMBEDDED_PAYLOAD`); wizard `ui::install` or silent `run_silent_install`.
- windows/setup/src/bin/uninstall.rs: `lanterna-uninstall.exe`, copied into the install folder; wizard or silent.
- windows/setup/src/bin/pack.rs: `lanterna-pack.exe`, build tool only (not shipped): `payload::pack`.
- scripts: windows/installer/build.ps1 (release build), windows/installer/test-install.ps1 (sandboxed end-to-end test), windows/installer/Version.ps1 (version from windows/Cargo.toml, installer name `Lanterna-Setup-<version>-x64.exe`).
FLOW:
1. build.ps1: needs `vendor\libmpv\licenses\README.txt`; `cargo build --release -p lanterna -p lanterna-setup`; stages lanterna.exe, libmpv-2.dll, FFmpeg DLLs (`avcodec-N` …), ffmpeg.exe, lanterna-uninstall.exe, `licenses\`, THIRD-PARTY-NOTICES.txt; optional signing of the two executables; `lanterna-pack` → `target\installer\lanterna.payload`; rebuild lanterna-setup with `LANTERNA_PAYLOAD` (windows/setup/build.rs embeds it) → `windows\installer\dist\Lanterna-Setup-<v>-x64.exe` (not versioned; prints size and SHA-256).
2. Payload (windows/setup/payload_format.rs + src/payload.rs): magic `LNTPAY01`, 4-byte LE manifest length, JSON manifest (`version` x.y.z, files with relative path, size, SHA-256), then one solid XZ stream. `extract_with` checks every hash and rejects invalid, case-conflicting or escaping paths.
3. Install (Engine::install_locked in src/engine/install.rs): operation lock → leave the install folder as working dir → extract to a staging folder next to the install folder → `check_downgrade` → write `install-manifest.json` (the list of files that are ours) → prepare shortcuts → close a running player (Restart Manager, src/restart.rs) → `commit` (last cancel point) → `swap_in` → publish registry entries + shortcuts → on any error roll back (`roll_back`) → retire the Inno uninstaller entry → `clean_old` → notify the shell of association changes.
4. Uninstall (src/engine/uninstall.rs): removes only files in the install manifest, shortcuts and registry entries Setup wrote; a foreign file or key stays; the uninstaller relocates itself to the temp folder and deletes the install folder when it exits (src/self_delete.rs). The wizard asks whether to delete settings and history (`%APPDATA%\Lanterna`, `%LOCALAPPDATA%\Lanterna`); default and silent mode keep them.
DATA: install folder `%LOCALAPPDATA%\Programs\Lanterna` (`/DIR=` overrides); registry under HKCU: `Software\Lanterna` (`Language`, `AutoUpdate` DWORD, `Capabilities`), uninstall key `Software\Microsoft\Windows\CurrentVersion\Uninstall\Lanterna` (`DisplayVersion`, `InstallLocation`, `UninstallString`, `QuietUninstallString`), ProgIDs `Lanterna.VideoFile` and `Lanterna.AudioFile`, `OpenWithProgids` and `Applications\lanterna.exe\SupportedTypes` for every extension in core/src/media/formats.rs (`VIDEO_EXTENSIONS`, `AUDIO_EXTENSIONS`), `RegisteredApplications`. Start menu link (and optional desktop link) carry AppUserModelID `Lanterna.Player`; the app sets the same ID at startup (windows/src/main.rs).
CONTRACT:
- Silent switches (Inno-compatible, so the updater and old scripts keep working): `/SILENT`, `/VERYSILENT`, `/DIR=`, `/LOG=`, `/LANG=` (also `italian`/`english`), `/ALLOW-DOWNGRADE`; `/SUPPRESSMSGBOXES`, `/NORESTART`, `/SP-` are accepted and ignored. The updater calls `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-` (features/windows-updates).
- Exit code 3 (`EXIT_DOWNGRADE_REFUSED`): a silent setup refused to install an older version over a newer one; nothing changed.
- Hidden `--test-root <dir>`: everything (install folder, Start menu, desktop, user data, registry `HKCU\Software\LanternaSetupTest\<id>`) happens inside the sandbox; `/LOG` outside it is ignored. Only for tests.
- The installed `lanterna.exe` is the "registered install" the updater trusts: it reads `InstallLocation` of the uninstall key.
RULES:
- Downgrade: `is_downgrade(offered, installed)` is true only when both versions parse and offered < installed. The wizard asks for confirmation (`Page::Welcome` → `downgrade_from`, then `allow_downgrade`); silent mode exits 3 unless `/ALLOW-DOWNGRADE`. Same or newer versions install without asking.
- Setup never changes the user's default apps (`UserChoice`): it registers Lanterna so it appears in "Open with" and Default apps; the finish page can open Windows Settings (`default_player`).
- A folder that is provably ours (manifest or Inno layout) is swapped whole; a folder with other files only has the known Lanterna files replaced (src/ownership.rs). Never wipe a shared folder.
- Only processes whose image is the install folder's own `lanterna.exe` are closed, never forced; any other user of the files, a reboot request or a lookup error fails the install before the swap.
- Upgrade keeps the user's choices: `AutoUpdate`, `Language`, desktop shortcut, unrelated files. Inno 0.2.0 migration is recognised through its uninstall key (`INNO_KEY`) and its `unins*` files.
- Cancel is accepted only until `commit`; after it the swap cannot be interrupted.
- Version bump: `version` in core, windows, windows/kit, windows/setup and macos/ffi must be equal (release workflow refuses otherwise; features system/release-ci).
- THIRD-PARTY-NOTICES.txt (windows/installer) lists libmpv components, licences, FFmpeg DLLs, how to replace `libmpv-2.dll` and where the source and build script live (`libmpv/` in the public repository); it and `licenses\` are installed in the app folder and removed on uninstall. Ship only an LGPL libmpv build.
- File-association texts follow the interface language: windows/src/platform/associations.rs `update_associations(lang)` rewrites the display names of `Lanterna.VideoFile`, `Lanterna.AudioFile` and the Capabilities description when the app language changes (called from windows/src/i18n/language.rs); it does nothing if the video ProgID key is missing (not installed). `Software\Lanterna\Language` is the installer's choice and is never rewritten there.
GOTCHAS:
- The silent updater and the wizard share Engine; setup tests are in windows/setup/src/tests.rs, windows/setup/tests/lifecycle.rs (real install flows; skipped on the hosted CI runner, run locally before a release) and windows/installer/test-install.ps1. Fixture: windows/setup/testdata/inno-registry.txt.
- A test build without `LANTERNA_PAYLOAD` embeds a fixture payload (`cfg(lanterna_fixture)`); its silent install refuses to run.
- Installer UI strings come from shared i18n through windows/kit (`setup_*` keys), not a Setup catalog.
- Code signing is optional in build.ps1 (`-CertThumbprint` or `-PfxPath`, env `LANTERNA_SIGN_*`); nothing is signed today, so SmartScreen warns on first run.
- Per platform: Windows only. macOS ships a universal ad-hoc-signed dmg, Linux a Flatpak; no installer crate there.
CHANGE: new file to ship → build.ps1 staging (it enters the manifest automatically). New registry value → windows/setup/src/registry.rs (`install_plan` and `uninstall_plan` together) and test-install.ps1. New switch → windows/setup/src/cli.rs. Verify with `cargo test -p lanterna-setup` and `powershell -File windows\installer\test-install.ps1` on Windows.
SEE: features/windows-updates, system/release-ci, system/build-windows, features/about-panel, features/media-formats, features/app-lifecycle
