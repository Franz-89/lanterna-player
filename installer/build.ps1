# Builds the release binary and the Inno Setup installer.
# Usage: powershell -File installer\build.ps1 [-Version 0.1.1]   (default: version in windows\Cargo.toml)
param(
    [string]$Version,
    [string]$Iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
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

cargo build --release -p lanterna
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
foreach ($f in 'target\release\lanterna.exe', 'target\release\libmpv-2.dll') {
    if (-not (Test-Path $f)) { throw "Missing $f" }
}

& $Iscc "/DAppVersion=$Version" "/DBuildDir=$root\target\release" "installer\lanterna.iss"
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }

$out = Join-Path $root "installer\dist\Lanterna-Setup-$Version-x64.exe"
$size = (Get-Item $out).Length
"Installer: $out ({0:N1} MB)" -f ($size / 1MB)
