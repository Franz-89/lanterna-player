# Builds the release binaries and the Rust installer (crate windows/setup/), without Inno Setup.
# Usage: powershell -File windows\installer\build.ps1 [-Version 0.2.1] [-OutDir <folder>]
#   -Version: default is the version in windows\Cargo.toml (it is recorded in the payload and shown
#             as the installed version).
#   -OutDir:  where Lanterna-Setup-<version>-x64.exe is written (default windows\installer\dist).
# Steps: cargo build (lanterna.exe, lanterna-uninstall.exe, lanterna-pack.exe) -> staging folder with
# the program files -> optional signing -> lanterna-pack makes the payload -> lanterna-setup is built
# again with the payload embedded (LANTERNA_PAYLOAD) -> optional signing of the setup.
# Code signing (optional): pass -CertThumbprint <sha1 of a code-signing certificate in the user's store>
# or -PfxPath <file.pfx> (password in the LANTERNA_SIGN_PFX_PASSWORD environment variable). The same
# values can come from LANTERNA_SIGN_THUMBPRINT / LANTERNA_SIGN_PFX. Without them nothing is signed.
param(
    [string]$Version,
    [string]$OutDir,
    [string]$CertThumbprint = $env:LANTERNA_SIGN_THUMBPRINT,
    [string]$PfxPath = $env:LANTERNA_SIGN_PFX,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location $root
. "$PSScriptRoot\Version.ps1"

if (-not $Version) { $Version = Get-LanternaVersion $root }
if (-not $OutDir) { $OutDir = Join-Path $root 'windows\installer\dist' }

if (-not (Test-Path 'vendor\libmpv\licenses\README.txt')) { throw 'Missing vendor\libmpv\licenses\README.txt: the installer must ship the libmpv licences (build libmpv with libmpv\build-libmpv.sh)' }

# A payload left in the environment would make this first build embed it.
Remove-Item Env:\LANTERNA_PAYLOAD -ErrorAction SilentlyContinue
cargo build --locked --release -p lanterna -p lanterna-setup
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$release = Join-Path $root 'target\release'
foreach ($f in 'lanterna.exe', 'libmpv-2.dll', 'ffmpeg.exe', 'lanterna-uninstall.exe', 'lanterna-pack.exe') {
    if (-not (Test-Path (Join-Path $release $f))) { throw "Missing $release\$f" }
}
# FFmpeg's shared libraries (libmpv and ffmpeg.exe use them); their names carry the major version.
$ffmpegDlls = foreach ($lib in 'avcodec', 'avformat', 'avutil', 'avfilter', 'swscale', 'swresample') {
    $dll = Get-ChildItem (Join-Path $release "$lib-*.dll") -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $dll) { throw "Missing $release\$lib-*.dll" }
    $dll.Name
}

# Staging folder: the program files, licences and the uninstaller.
$work = Join-Path $root 'target\installer'
$stage = Join-Path $work 'stage'
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
foreach ($f in @('lanterna.exe', 'libmpv-2.dll', 'ffmpeg.exe', 'lanterna-uninstall.exe') + $ffmpegDlls) {
    Copy-Item (Join-Path $release $f) $stage
}
# Licences of libmpv and the libraries linked into it (LGPL: the user must be able to read them and replace the DLL).
Copy-Item 'vendor\libmpv\licenses' (Join-Path $stage 'licenses') -Recurse
Copy-Item 'shared\icons\material\LICENSE' (Join-Path $stage 'licenses\Material-Symbols-Apache-2.0.txt')
Copy-Item 'windows\installer\THIRD-PARTY-NOTICES.txt' $stage
# Lanterna's own licence (GPL-3.0-or-later) and the attribution notices of the linked Rust crates.
Copy-Item 'LICENSE' $stage
$python = Get-Command python -ErrorAction SilentlyContinue
if (-not $python) { $python = Get-Command py -ErrorAction SilentlyContinue }
if (-not $python) { throw 'Python 3 is needed to generate THIRD-PARTY-RUST.txt (tools\gen-rust-notices.py)' }
& $python.Source -I tools\gen-rust-notices.py --manifest-path windows\Cargo.toml --manifest-path windows\setup\Cargo.toml `
    --target x86_64-pc-windows-msvc --out (Join-Path $stage 'THIRD-PARTY-RUST.txt')
if ($LASTEXITCODE -ne 0) { throw 'gen-rust-notices.py failed' }
# A release must not lose a notice silently.
foreach ($f in 'LICENSE', 'THIRD-PARTY-NOTICES.txt', 'THIRD-PARTY-RUST.txt', 'licenses\README.txt') {
    $item = Get-Item (Join-Path $stage $f) -ErrorAction SilentlyContinue
    if (-not $item -or $item.Length -eq 0) { throw "Missing or empty $f in the installer files" }
}

$signtool = $null
$signArgs = @()
if ($CertThumbprint -or $PfxPath) {
    # Newest signtool.exe from the Windows SDK.
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } -ErrorAction SilentlyContinue | Select-Object -Last 1
    if (-not $signtool) { throw 'signtool.exe not found (Windows SDK)' }
    $signArgs = @('sign', '/fd', 'SHA256', '/td', 'SHA256', '/tr', $TimestampUrl)
    if ($CertThumbprint) {
        $signArgs += @('/sha1', $CertThumbprint)
    } else {
        if (-not (Test-Path $PfxPath)) { throw "PFX not found: $PfxPath" }
        $signArgs += @('/f', (Resolve-Path $PfxPath).Path)
        if ($env:LANTERNA_SIGN_PFX_PASSWORD) { $signArgs += @('/p', $env:LANTERNA_SIGN_PFX_PASSWORD) }
    }
    'Signing enabled with ' + $signtool.FullName
}
function Sign-File($path) {
    if (-not $signtool) { return }
    & $signtool.FullName @signArgs $path
    if ($LASTEXITCODE -ne 0) { throw "Signing $path failed" }
}
# Stops when one of $Paths needs the Visual C++ runtime. It is not part of Windows: on a PC without it
# the program shows a system error and never starts, so a silent installation waits for ever.
# The names are looked for in the whole file, which also finds libraries loaded on demand.
function Assert-NoVisualCppRuntime([string[]]$Paths) {
    foreach ($path in $Paths) {
        $text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($path))
        $found = [regex]::Match($text, '(?i)(vcruntime|msvcp|concrt|vcomp)\d+\w*\.dll')
        if ($found.Success) { throw "$path needs $($found.Value), which is not part of Windows (see .cargo\config.toml)" }
    }
}
Assert-NoVisualCppRuntime @(Get-ChildItem "$stage\*.exe", "$stage\*.dll" | ForEach-Object FullName)
# The program and the uninstaller, before they are packed into the setup.
Sign-File (Join-Path $stage 'lanterna.exe')
Sign-File (Join-Path $stage 'lanterna-uninstall.exe')

# The payload: the manifest with hashes and the compressed files.
$payload = Join-Path $work 'lanterna.payload'
& (Join-Path $release 'lanterna-pack.exe') --out $payload --version $Version $stage
if ($LASTEXITCODE -ne 0) { throw 'lanterna-pack failed' }

# The setup embeds the payload at build time. windows\setup\build.rs reruns when LANTERNA_PAYLOAD or the file changes.
$env:LANTERNA_PAYLOAD = $payload
try {
    cargo build --locked --release -p lanterna-setup
    if ($LASTEXITCODE -ne 0) { throw 'cargo build of the setup failed' }
} finally {
    Remove-Item Env:\LANTERNA_PAYLOAD -ErrorAction SilentlyContinue
}

New-Item -ItemType Directory -Force $OutDir | Out-Null
$out = Join-Path $OutDir (Get-InstallerName $Version)
Assert-NoVisualCppRuntime (Join-Path $release 'lanterna-setup.exe')
Copy-Item (Join-Path $release 'lanterna-setup.exe') $out -Force
Sign-File $out

$size = (Get-Item $out).Length
$hash = (Get-FileHash $out -Algorithm SHA256).Hash
"Installer: $out ({0:N1} MB, $size bytes)" -f ($size / 1MB)
"SHA-256:   $hash"
