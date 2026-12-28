# Windows installer

Per-user installer written in Rust (crate `windows/setup/`: `lanterna-setup`, `lanterna-uninstall`, `lanterna-pack`). It needs no administrator rights and installs to `%LOCALAPPDATA%\Programs\Lanterna`. No third-party installer tool is needed to build it: the only requirements are the Rust toolchain and, optionally, `signtool` for signing.

- `lanterna-setup.exe`: the installer, with the payload (program files) embedded. Interactive wizard, or silent with the Inno-compatible switches `/SILENT`, `/VERYSILENT`, `/SUPPRESSMSGBOXES`, `/NORESTART`, `/SP-` (the last three are accepted and ignored), `/DIR=<folder>`, `/LOG=<file>`, `/LANG=<code>`, so the in-app updater and existing scripts keep working. Setup never installs an older version over a newer one on its own: the wizard asks for confirmation first, and a silent run stops with exit code 3 and changes nothing unless `/ALLOW-DOWNGRADE` is given.
- `lanterna-uninstall.exe`: the uninstaller copied into the install folder.
- `lanterna-pack.exe`: a build tool that turns the staging folder into the payload (not shipped).
- `--test-root <folder>`: runs the installer or uninstaller entirely inside a sandbox (install folder, Start menu, desktop, user data and registry under `HKCU\Software\LanternaSetupTest\<id>`). Used by `test-install.ps1`; never use it for a real install.

## Build

```powershell
powershell -File windows\installer\build.ps1                       # version from windows\Cargo.toml
powershell -File windows\installer\build.ps1 -Version 0.2.1 -OutDir C:\temp\out
```

The script checks that `vendor\libmpv\licenses\README.txt` exists (otherwise it fails early), then:

1. `cargo build --release -p lanterna -p lanterna-cli -p lanterna-setup` (`lanterna.exe`, `lanterna-cli.exe`, `lanterna-uninstall.exe`, `lanterna-pack.exe`);
2. assembles `target\installer\stage`: `lanterna.exe`, `libmpv-2.dll`, FFmpeg's DLLs (`avcodec-N.dll`, `avformat-N.dll`, `avutil-N.dll`, `avfilter-N.dll`, `swscale-N.dll`, `swresample-N.dll`, used by libmpv) and `ffmpeg.exe` (TV casting), `lanterna-uninstall.exe`, `bin\lanterna.exe` (the command line, built as `lanterna-cli.exe`), `licenses\` and `THIRD-PARTY-NOTICES.txt`; the install manifest lists them, so an update with a new FFmpeg version removes the old DLL names;
3. stops if one of those programs needs the Visual C++ runtime (`VCRUNTIME140.dll`): it is not part of Windows, and a PC without it could not even start the setup. `.cargo/config.toml` links it into the programs; the setup is checked too;
4. when a certificate is given, signs every program and library of that folder (`Signing.ps1` recognises them by content, so libmpv, FFmpeg and any file added later are included);
5. `lanterna-pack` turns the folder into `target\installer\lanterna.payload` (manifest with SHA-256 hashes + xz data);
6. builds `lanterna-setup` again with `LANTERNA_PAYLOAD` pointing at the payload (`windows\setup\build.rs` embeds it and reruns when the variable or the file changes), copies it to `windows\installer\dist\Lanterna-Setup-<version>-x64.exe` (not versioned), signs it and prints its size and SHA-256.

Code signing is optional: `-CertThumbprint <sha1>` (certificate in the user's store) or `-PfxPath <file.pfx>` (password in `LANTERNA_SIGN_PFX_PASSWORD`); the same values can come from `LANTERNA_SIGN_THUMBPRINT` / `LANTERNA_SIGN_PFX`. Without them nothing is signed. The Microsoft Store refuses an installer that holds an unsigned program or library. A signed `libmpv-2.dll` can still be replaced with another build: the player does not check its signature.

## What it registers

The `bin` folder of the install is added to the user's `PATH` (`HKCU\Environment`), so `lanterna` works in a terminal opened from then on; the other entries and the type of the value stay as they are.

Everything goes under `HKCU` and is removed on uninstall:

- ProgIDs `Lanterna.VideoFile` (video extensions), `Lanterna.Video360File` (`.insv`, `.osv`: Insta360 and DJI 360 containers), `Lanterna.AudioFile` (audio extensions), `Lanterna.ImageFile` (picture extensions) and `Lanterna.ModelFile` (3D model extensions), each with its own icon (resources of `lanterna.exe`, referenced by negative id) and `"<install dir>\lanterna.exe" "%1"` as the open command;
- `OpenWithProgids` entries for every video, audio, picture and 3D model extension listed in `core/src/media/formats.rs` (each extension points to the ProgID of its kind), so Lanterna appears in "Open with";
- `Software\Classes\Applications\lanterna.exe`, `Capabilities` and a `RegisteredApplications` value, so Lanterna appears in Windows Default Apps. SVG, SVGZ and PSD pictures are listed in "Open with" only, not on that page.

It never changes the user's default apps (`UserChoice`): the user chooses Lanterna in Settings.

The Start menu shortcut carries the AppUserModelID `Lanterna.Player`. The app sets the same ID at startup, so the taskbar and the "now playing" panel show "Lanterna".

## Licences

libmpv is an LGPL build made by `libmpv/build-libmpv.sh`. The installer ships:

- `{app}\licenses\` with the licence texts from `vendor\libmpv\licenses\` (`README.txt` lists every component, its version, licence and source URL);
- `{app}\THIRD-PARTY-NOTICES.txt` (`windows\installer\THIRD-PARTY-NOTICES.txt`): components, how to replace `libmpv-2.dll` with another build, and where the source and the build script are. The build script and its rebuild steps are published in the `libmpv` folder of the public [lanterna-player](https://github.com/Franz-89/lanterna-player/tree/HEAD/libmpv) repository; that folder is the single copy of the script.

Both are removed on uninstall. Never ship a GPL libmpv build.

## Upgrade and uninstall

- Installing over a Lanterna 0.2.0 installed by the old Inno Setup migrates it: the install folder is recognised through the Inno uninstall entry, the Inno uninstaller files (`unins000.exe`/`.dat`) and that entry are retired, the new uninstall entry is written, and the user's choices (`AutoUpdate`, `Language`, desktop shortcut) and any unrelated file in the folder are kept.
- Installing a newer version over an existing one closes a running Lanterna and keeps the user's settings.
- A Setup from before the command line, run by hand over an install that has it (the wizard asks first), does not know the `PATH` entry: it stays behind, pointing at a folder with no program in it. That does no harm.
- `lanterna-uninstall.exe` (also started from Settings > Apps) removes only the files listed in the install manifest, the shortcuts, and the registry entries written by the installer; files and other programs' keys that are not ours are left alone, and it deletes itself at the end. It also removes the inbound firewall rule the player adds for casting to a TV (`Lanterna (trasmissione alla TV)`, created by the player with a UAC prompt): the machine-wide firewall needs administrator rights, so the interactive uninstaller asks for one UAC prompt, and only when the rule exists; a silent uninstall never prompts and leaves the rule unless it already runs as administrator. The interactive uninstaller asks whether to delete settings and history (`%APPDATA%\Lanterna`, `%LOCALAPPDATA%\Lanterna`); the default, and silent mode, keep them.

## Test

Run `powershell -File windows\installer\test-install.ps1`. It builds a temporary newer version (0.2.1) and runs everything inside `--test-root` sandboxes below the temp folder: install folder, Start menu, desktop, user data and the registry (`HKCU\Software\LanternaSetupTest\<id>`, the id is in the sandbox's `registry-id.txt`). The Lanterna installed on the PC is never touched. It checks:

- install (files, licences, uninstaller, version in the uninstall entry), shortcuts and AppUserModelID, registration of ProgIDs, `OpenWithProgids`, `SupportedTypes`, Capabilities, `AutoUpdate` and `Language` for every extension in `core/src/media/formats.rs`;
- launch of the sandbox `lanterna.exe` with the registered command (`--profile-dir` in a temp folder), and its closing by PID;
- upgrade over the running app (closed by Restart Manager, version updated, user data kept, `AutoUpdate = 0` and the absent desktop shortcut kept, unrelated file in the folder kept);
- uninstall (files, shortcut and registry removed, other programs' `.ext` keys and user data kept);
- migration from a fake Inno Setup 0.2.0 layout, and the Inno switches `/SILENT /LANG=it`.

The real `UserChoice` default handlers are only read, to prove they never change. Not covered in the sandbox: a silent update started by a genuine installed 0.2.0 app (done in the final verification on the real install).

## Releases

Releases are built by `.github/workflows/release.yml` and published by `sign-release.ps1` on the PC that holds the code-signing certificate.

1. Bump `version` in `core`, `windows`, `windows/kit` and `windows/setup` (`Cargo.toml`, all four equal) and in `Cargo.lock` (`cargo update -w`). The macOS and Linux apps are released with the same version: set it too in `macos/ffi/Cargo.toml` (and `macos/ffi/Cargo.lock`, `cargo update -w` there), in `CFBundleShortVersionString` of `macos/Info.plist`, in `linux/Cargo.toml` and as the newest `<release>` of the Linux AppStream metadata. The workflow refuses to release when they differ.
2. Write `docs/release-notes/v<version>.md` (it becomes the release body). The site reads the version and the sizes from the published release.
3. Open a pull request `initial-development` -> `main`. Merging it runs the workflow: it checks the versions and the notes, runs clippy and the tests, builds the installer, the universal macOS app (`Lanterna-<version>-macOS-universal.dmg`, ad-hoc signed, not notarized) and the Linux Flatpak bundles (`Lanterna-<version>-x86_64.flatpak`, `-aarch64.flatpak`, built on branch `stable` and signed with the Flatpak repository's GPG key), tags the merge commit `v<version>`, creates the release `v<version>` as a **draft** with those files and checks the asset digests. A draft is invisible to users and to the in-app updater. If the tag already exists (a merge without a version bump) it does nothing.
4. Sign and publish, on the signing PC: connect SimplySign Desktop (one-time code from the SimplySign phone app), then run `powershell -File windows\installer\sign-release.ps1 <version>`. It exports the tag into `target\sign-release\v<version>\src` (the `target` folder inside it is kept between runs, so later builds are incremental), downloads the pinned libmpv and checks its SHA-256, builds the installer with the tag's own `build.ps1` signing every program and library and then the setup (SimplySign may ask to confirm each signature), verifies all the signatures and their timestamps (a tag whose `build.ps1` signs fewer files fails here: use the `sign-release.ps1` of that tag), keeps a copy of the unsigned asset in `target\sign-release\v<version>\previous`, replaces it in the draft, checks the digest, publishes the release as latest and checks that `releases/latest` serves the signed file. Options: `-SkipUpload` (dry run: build and sign only), `-NoPublish` (upload to the draft, publish later from GitHub), `-Republish` (replace the installer of an already published release), `-CertThumbprint <sha1>` (when the store holds more than one code-signing certificate). Publishing the release also rebuilds the signed Flatpak repository at `https://lanternaplayer.com/flatpak` (`.github/workflows/pages.yml`).
5. Dry run of the workflow: Actions > Release > Run workflow on any branch, with "publish" off. It builds and tests everything and leaves the installer, the DMG and the bundles as run artifacts for 7 days.

The certificate is Certum "Open Source Code Signing in the Cloud" (subject "Open Source Developer Francesco Annunziato", valid until 2027-12-19, renewed yearly). Its key never leaves Certum's cloud and every signing session needs the owner's one-time code, which is why the runner cannot sign. The signatures carry an RFC 3161 timestamp, so they stay valid after the certificate expires. It is an Authenticode certificate for Windows only: macOS accepts only Apple's Developer ID certificates (plus notarization), and Flatpak bundles and repositories are signed with a GPG key, so the macOS and Linux files are not affected by it.

The Windows player updates itself from these releases (see `docs/agent/features/windows-updates.md`): it reads `releases/latest`, ignores drafts and pre-releases, and accepts a release only if its tag is `vX.Y.Z` and it has an asset named exactly `Lanterna-Setup-X.Y.Z-x64.exe` with a SHA-256 `digest` that GitHub computes. So never rename the installer asset, and publish releases as final (not pre-release). The player downloads the installer to its data folder, checks the digest, and runs it with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-` when it closes. Only a registered install updates (not a portable or `--profile-dir` copy), and automatic updates can be turned off in Settings (registry `AutoUpdate`, written by this installer). The digest is the updater's integrity check; `sign-release.ps1` replaces the asset before publishing, so the digest it checks is the signed installer's.

The build needs libmpv and FFmpeg, which are not in git: the workflow downloads the pinned service release `libmpv-bin-<n>` (asset and SHA-256 in the `env:` block of the workflow). When libmpv or FFmpeg change, publish a new `libmpv-bin-<n+1>` release and update that block.

The Windows job skips `core/tests/rendering.rs` (it needs a visible window and a GPU), `core/tests/cast_controller.rs` and `core/tests/integration/` (a folder, one test target named `integration`; they need `samples/`, which is not in git) and `windows/setup/tests/lifecycle.rs` (real install flows that do not run on the hosted runner): run those locally before a release. It runs the core tests one at a time.
