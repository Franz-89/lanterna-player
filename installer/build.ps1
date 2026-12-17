# Builds the release binary and the Inno Setup installer.
# Usage: powershell -File installer\build.ps1 [-Version 0.1.1]   (default: version in windows\Cargo.toml)
# Code signing (optional): pass -CertThumbprint <sha1 of a code-signing certificate in the user's store>
# or -PfxPath <file.pfx> (password in the LANTERNA_SIGN_PFX_PASSWORD environment variable). The same
# values can come from LANTERNA_SIGN_THUMBPRINT / LANTERNA_SIGN_PFX. Without them nothing is signed.
param(
    [string]$Version,
    [string]$Iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    [string]$CertThumbprint = $env:LANTERNA_SIGN_THUMBPRINT,
    [string]$PfxPath = $env:LANTERNA_SIGN_PFX,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Version) {
    $m = Select-String -Path 'windows\Cargo.toml' -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $m) { throw 'No version found in windows\Cargo.toml' }
    $Version = $m.Matches[0].Groups[1].Value
}
if (-not (Test-Path $Iscc)) {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $Iscc = $cmd.Source } else { throw "ISCC.exe not found (Inno Setup 6). Looked at: $Iscc" }
}

if (-not (Test-Path 'vendor\libmpv\licenses\README.txt')) { throw 'Missing vendor\libmpv\licenses\README.txt: the installer must ship the libmpv licences (build libmpv with windows\tools\build-libmpv.sh)' }
cargo build --release -p lanterna
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
foreach ($f in 'target\release\lanterna.exe', 'target\release\libmpv-2.dll', 'target\release\ffmpeg.exe') {
    if (-not (Test-Path $f)) { throw "Missing $f" }
}
# FFmpeg's DLLs carry the library version in their names (avcodec-63.dll): exactly one of each must be there.
foreach ($n in 'avcodec', 'avformat', 'avutil', 'avfilter', 'swscale', 'swresample') {
    if ((Get-ChildItem "target\release\$n-*.dll" -ErrorAction SilentlyContinue | Measure-Object).Count -ne 1) { throw "Expected exactly one target\release\$n-*.dll (copy the whole libmpv build into vendor\libmpv and rebuild)" }
}

$isccArgs = @("/DAppVersion=$Version", "/DBuildDir=$root\target\release")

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
    # The program itself, before it is packed into the setup.
    & $signtool.FullName @signArgs 'target\release\lanterna.exe'
    if ($LASTEXITCODE -ne 0) { throw 'Signing lanterna.exe failed' }
    # ISCC signs the setup and the uninstaller through the "lanternasign" tool ($f is the quoted file).
    # Quotes are written as Inno's $q: Windows PowerShell mangles literal quotes inside native arguments.
    $quoted = ($signArgs | ForEach-Object { if ($_ -match '\s') { '$q' + $_ + '$q' } else { $_ } }) -join ' '
    $isccArgs += @('/DSign', ('/Slanternasign=$q' + $signtool.FullName + '$q ' + $quoted + ' $f'))
    'Signing enabled with ' + $signtool.FullName
}

& $Iscc @isccArgs "installer\lanterna.iss"
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }

$out = Join-Path $root "installer\dist\Lanterna-Setup-$Version-x64.exe"
$size = (Get-Item $out).Length
"Installer: $out ({0:N1} MB)" -f ($size / 1MB)
