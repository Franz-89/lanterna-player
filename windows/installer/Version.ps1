# Version and file name of the installer, shared by build.ps1 and test-install.ps1.
# Dot-source this file:  . "$PSScriptRoot\Version.ps1"

# The version of the player, read from windows\Cargo.toml under $RepoRoot.
function Get-LanternaVersion([string]$RepoRoot) {
    $m = Select-String -Path (Join-Path $RepoRoot 'windows\Cargo.toml') -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $m) { throw 'No version found in windows\Cargo.toml' }
    $m.Matches[0].Groups[1].Value
}

# The file name of the installer of $Version.
function Get-InstallerName([string]$Version) { "Lanterna-Setup-$Version-x64.exe" }
