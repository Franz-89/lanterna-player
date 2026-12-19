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

if (-not $Version) {
    $m = Select-String -Path 'windows\Cargo.toml' -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $m) { throw 'No version found in windows\Cargo.toml' }
    $Version = $m.Matches[0].Groups[1].Value
}
if (-not $OutDir) { $OutDir = Join-Path $root 'windows\installer\dist' }

if (-not (Test-Path 'vendor\libmpv\licenses\README.txt')) { throw 'Missing vendor\libmpv\licenses\README.txt: the installer must ship the libmpv licences (build libmpv with windows\tools\build-libmpv.sh)' }

# A payload left in the environment would make this first build embed it.
Remove-Item Env:\LANTERNA_PAYLOAD -ErrorAction SilentlyContinue
cargo build --release -p lanterna -p lanterna-setup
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
Copy-Item 'windows\installer\THIRD-PARTY-NOTICES.txt' $stage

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
    cargo build --release -p lanterna-setup
    if ($LASTEXITCODE -ne 0) { throw 'cargo build of the setup failed' }
} finally {
    Remove-Item Env:\LANTERNA_PAYLOAD -ErrorAction SilentlyContinue
}

New-Item -ItemType Directory -Force $OutDir | Out-Null
$out = Join-Path $OutDir "Lanterna-Setup-$Version-x64.exe"
Copy-Item (Join-Path $release 'lanterna-setup.exe') $out -Force
Sign-File $out

$size = (Get-Item $out).Length
$hash = (Get-FileHash $out -Algorithm SHA256).Hash
"Installer: $out ({0:N1} MB, $size bytes)" -f ($size / 1MB)
"SHA-256:   $hash"
