---
type: Agent Card
title: Windows updates
description: In-app update of the Windows player from the GitHub releases feed: check, verified download, silent install on exit.
tags: [windows, updates, release]
status: active
source_kind: agent-written
timestamp: 2026-12-28T12:23:26+01:00
covers: [windows/src/updates/**, windows/src/updates.rs, windows/kit/src/platform/download.rs, windows/kit/src/platform/download/**, core/src/common/download.rs, core/src/common/download/**, core/src/common/resume.rs]
src_hash: b5d33b16a99b
---
PURPOSE: keep the installed Windows player current without a pop-up: download a newer installer in the background, install it silently when the player closes. Windows only; macOS (dmg) and Linux (the Flatpak updates from Lanterna's signed Flatpak repository through `flatpak update` or the software center) have no updater in the app by design.
ENTRY: windows/src/app/lifecycle.rs sets TIMER_UPDATE 10 s after start (only when no file is opened at launch) → App::on_update_timer → App::trigger_update_tasks → thread `lanterna-update` → update::check_startup_version, update::check_and_download(data_dir, false)
- manual: Settings "Check now" → App::update_check_now (windows/src/panels/settings/settings_ui.rs) → check_and_download(data_dir, true) → CoreEvent::UpdateCheck → App::on_update_check (sets `manual_update_ready`)
- exit: windows/src/main.rs after the message loop → App::exit_update_info → update::install_on_exit(data_dir, enabled)
FLOW:
1. check_and_download takes CHECK_LOCK (auto and manual checks never download together), removes leftovers (`cleanup_other_installers`), skips when `check_due` is false (24 h since `last_check`; a stored future time counts as due) unless forced.
2. fetch_and_stage: `http_get` of the feed (`releases/latest` of Franz-89/lanterna-player, ≤ 1 MiB) → `parse_release`: not draft, not pre-release, tag `vX.Y.Z`, asset named exactly `Lanterna-Setup-X.Y.Z-x64.exe`, with a `digest` of the form `sha256:<hex>`.
3. Ignores the release unless version > running version (`CARGO_PKG_VERSION`) and the asset URL starts with `https://github.com/Franz-89/lanterna-player/releases/download/`.
4. Downloads with `fetch_verified` (core's pinned download over WinHTTP) to `<data dir>/updates/<name>`, through a partial file named after the digest (≤ 200 MiB; the size is the asset's `size`, which must match exactly). The hash is computed while the bytes arrive, compared with the feed digest, then the file is renamed to `.exe`. A mismatch deletes the partial file and the check fails; a network failure keeps it, and the next check (an hour later) continues it (cleanup at the start of a check leaves partial files alone; only updates turned off or a void pending version wipe them) with a `Range` request when the server answers for exactly those bytes. A partial file of another installer has another name and is never continued; those untouched for 7 days are removed.
5. state.toml gets `pending` = version and `pending_sha256`; outcome `CheckOutcome::Ready(version)`. `last_check` is stored as now on success; after a failure it is stored 23 h earlier, so the next try is about an hour later.
6. install_on_exit (after engine shutdown, only when `exit_update_info` says enabled and not `--measure`): re-hashes the pending installer against `pending_sha256`, launches it detached and hidden (`launch_installer_detached`: `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-`, working folder = the updates folder, not the install folder, because the installer renames the install folder). Does not wait. While a command line is working (named mutex `core::CLI_WORKING_MUTEX`, held by `lanterna_cli`) nothing is launched and `pending` stays for the next exit.
7. Next start: `check_startup_version` clears `pending` once running version ≥ pending, deletes installers, and returns the new version when it is higher than `last_version` → CoreEvent::UpdateNotice → OSD "Updated to X" (`Osd::UpdatedTo`).
DATA: `<data dir>/updates/state.toml` (`last_check`, `last_version`, `pending`, `pending_sha256`; hand-parsed, guarded by STATE_LOCK); installers `Lanterna-Setup-X.Y.Z-x64.exe` and `.part` in the same folder; setting `auto_update` (settings.toml, optional) and registry `HKCU\Software\Lanterna\AutoUpdate` (DWORD, written by the installer).
CONTRACT:
- Feed = GitHub Releases API; the release workflow (.github/workflows/release.yml) must publish the installer under the exact name and GitHub must expose its `digest`. See features/windows-installer for the file and the `/VERYSILENT` switches the installer accepts.
- Enabled = `is_enabled(setting, registry)`: user setting, else installer registry value, else on. Settings row "Automatic updates" changes only the setting.
- The updater checks no code signature: its only integrity check is the SHA-256 the GitHub API reports for the asset, fetched over HTTPS from the same repository. Released installers and `lanterna.exe` are Authenticode-signed (windows/installer/sign-release.ps1 replaces the draft's unsigned asset before publishing, so the digest the updater sees is the signed file's), but the updater does not verify that signature. Anyone who can alter the release assets or the API answer can push code to every installed player.
RULES:
- Only the registered install may update: `updates_allowed` = no `--profile-dir` and the running exe sits directly in the folder named by `HKCU\...\Uninstall\Lanterna\InstallLocation` (`exe_in_install_folder`, case-insensitive, `\\?\` stripped). A portable, extracted, developer or sandbox copy never checks, downloads or installs, and Settings "Check now" reports failure.
- Updates only move forward: `version <= running` is ignored; pre-releases and drafts never match.
- Auto-update off at exit → `install_on_exit` deletes every installer in the folder and clears `pending`. A manual check that found a release (`manual_update_ready`) installs on exit even when automatic updates are off.
- `pending` stays after a launch (the hidden installer may fail: antivirus lock, another Setup); the next exit retries until the running version catches up.
- A missing installer, bad pending version or missing/mismatching hash clears `pending` (and deletes a mismatching file); a hash read error keeps it for the next exit.
- Feed and download URLs are `https`; the plain `http://127.0.0.1:` feed override (`LANTERNA_UPDATE_FEED`) and `LANTERNA_UPDATE_VERSION` exist in debug builds only.
GOTCHAS:
- `windows/kit/src/platform/download.rs` (in the kit, so that programs other than the player can use it; the app names it `updates::download`) holds only the WinHTTP transport (system proxy and certificate store; only `https` addresses, in debug builds also plain `http` to this PC; WinHTTP's redirect policy is off and every redirect is followed by hand through core's `redirect_target`, `https` only) and the feed GET. The partial file, resume, size and SHA-256 rules are core's `fetch_verified_with`, shared with the Windows speech component installer (windows/src/speech/install.rs) and with Linux and macOS: a change there affects model downloads too. `parse_release` needs the asset's `size`; a release without it is ignored.
- `parse_version` rejects tags with `-`: a tag `v0.7.0-rc1` is not a version.
- State and installers live under the user data dir; with `--profile-dir` the data dir moves, which is another reason sandbox runs never update.
- Tests: windows/src/updates/update/tests.rs, windows/kit/src/platform/download/tests.rs.
- Per platform, Windows: everything above. macOS and Linux have no updater: no Settings rows, `Settings.auto_update` unused.
- Per platform, core/src/common/download.rs: the same pinned download (partial file, size, SHA-256, 60 s stall) for Linux and macOS speech components through the `ureq` transport (https-only redirects) (linux/src/speech/platform.rs, macos/ffi/src/speech/platform.rs); it never updates the app itself.
CHANGE: new feed field or asset rule → `parse_release` (+ release.yml naming + installer name in windows/installer/Version.ps1). New update setting → windows/src/updates/tasks.rs and the settings row. Verify with `cargo test -p lanterna updates` on Windows and the sandboxed installer test (features/windows-installer).
SEE: features/windows-installer, features/settings-panel-windows, features/speech-generation, system/release-ci
