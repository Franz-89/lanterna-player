# Signs the Windows installer of a release built by CI and publishes it.
# Usage: powershell -File windows\installer\sign-release.ps1 -Version 0.8.0 [-CertThumbprint <sha1>]
#        [-Repo Franz-89/lanterna-player] [-Republish] [-NoPublish] [-SkipUpload]
# CI creates tag v<version> and a DRAFT release with an UNSIGNED installer. This script (run on the PC
# where SimplySign Desktop is connected) rebuilds the installer from the tag with signing enabled,
# verifies the signatures of the setup and of every program and library in it, replaces the release
# asset and publishes the draft. A tag whose build.ps1 signs fewer files fails the check: use the
# sign-release.ps1 of that tag.
#   -Republish:  allow replacing the installer of a release that is already published.
#   -NoPublish:  upload the signed installer but leave the release a draft.
#   -SkipUpload: dry run: build, sign and verify locally, change nothing on GitHub.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$CertThumbprint = $env:LANTERNA_SIGN_THUMBPRINT,
    [string]$Repo = 'Franz-89/lanterna-player',
    [switch]$Republish,
    [switch]$NoPublish,
    [switch]$SkipUpload
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Signing.ps1"

$Version = $Version.TrimStart('v')
$tag = "v$Version"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$installerName = "Lanterna-Setup-$Version-x64.exe"

foreach ($tool in 'gh', 'git') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is not installed or not on PATH" }
}

function Get-Release {
    # Returns the release as an object, or $null when it does not exist.
    $json = & gh release view $tag --repo $Repo --json tagName,isDraft,assets
    if ($LASTEXITCODE -ne 0) { return $null }
    return ($json -join "`n") | ConvertFrom-Json
}
function Find-Asset($release, [string]$name) {
    return @($release.assets | Where-Object { $_.name -eq $name }) | Select-Object -First 1
}

# 2. The release.
$release = Get-Release
if (-not $release) {
    if (-not $SkipUpload) { throw "Release $tag not found in $Repo (has the release workflow finished?)" }
    Write-Warning "Release $tag not found in $Repo; continuing because of -SkipUpload"
} else {
    if (-not $release.isDraft -and -not $Republish -and -not $SkipUpload) {
        throw "Release $tag is already published. Use -Republish to replace its installer."
    }
    if (-not (Find-Asset $release $installerName)) { Write-Warning "Release $tag has no asset named $installerName" }
}
$wasDraft = ($release -and $release.isDraft)

# 3. The tag commit.
& git -C $root fetch origin "refs/tags/${tag}:refs/tags/${tag}" --force
if ($LASTEXITCODE -ne 0) { throw "git fetch of tag $tag failed" }
$commit = (& git -C $root rev-parse "$tag^{commit}")
if ($LASTEXITCODE -ne 0 -or -not $commit) { throw "Cannot resolve tag $tag" }
"Tag $tag is commit $commit"

# 4. The signing certificate and signtool.
$hint = 'Connect SimplySign Desktop first (the certificate appears in the user store only while it is connected)'
$now = Get-Date
if (-not $CertThumbprint) {
    $candidates = @(Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert -ErrorAction SilentlyContinue |
        Where-Object { $_.HasPrivateKey -and $_.NotAfter -gt $now -and $_.NotBefore -le $now })
    if ($candidates.Count -eq 0) { throw $hint }
    if ($candidates.Count -gt 1) {
        $list = ($candidates | ForEach-Object { "  $($_.Subject)  $($_.Thumbprint)" }) -join "`n"
        throw "Several code-signing certificates found, pass -CertThumbprint:`n$list"
    }
    $CertThumbprint = $candidates[0].Thumbprint
    'Using certificate: ' + $candidates[0].Subject
}
$CertThumbprint = ($CertThumbprint -replace '\s', '').ToUpper()
$cert = Get-Item "Cert:\CurrentUser\My\$CertThumbprint" -ErrorAction SilentlyContinue
if (-not $cert) { throw "Certificate $CertThumbprint not found in Cert:\CurrentUser\My. $hint" }
if (-not $cert.HasPrivateKey) { throw "Certificate $CertThumbprint has no private key. $hint" }
if ($cert.NotAfter -le $now -or $cert.NotBefore -gt $now) { throw "Certificate $CertThumbprint is not valid now (valid $($cert.NotBefore) to $($cert.NotAfter))" }

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Directory.Parent.Name } -ErrorAction SilentlyContinue | Select-Object -Last 1
if (-not $signtool) { throw 'signtool.exe not found (Windows SDK)' }

# 5. Work folder and source tree of the tag. src\target is kept so cargo rebuilds incrementally.
$work = Join-Path $root "target\sign-release\$tag"
$src = Join-Path $work 'src'
New-Item -ItemType Directory -Force $src | Out-Null
Get-ChildItem $src -Force | Where-Object { $_.Name -ne 'target' } | Remove-Item -Recurse -Force
$tar = Join-Path $work 'src.tar'
& git -C $root archive --format=tar -o $tar $commit
if ($LASTEXITCODE -ne 0) { throw 'git archive failed' }
& "$env:SystemRoot\System32\tar.exe" -xf $tar -C $src
if ($LASTEXITCODE -ne 0) { throw 'tar extraction failed' }
Remove-Item $tar -Force

# 6. libmpv, as pinned by the exported workflow.
$workflow = Get-Content (Join-Path $src '.github\workflows\release.yml') -Raw
function Get-WorkflowEnv([string]$name) {
    $m = [regex]::Match($workflow, "(?m)^\s*${name}:\s*(\S+)")
    if (-not $m.Success) { throw "$name not found in the exported release.yml" }
    return $m.Groups[1].Value
}
$mpvTag = Get-WorkflowEnv 'LIBMPV_TAG'
$mpvAsset = Get-WorkflowEnv 'LIBMPV_ASSET'
$mpvSha = (Get-WorkflowEnv 'LIBMPV_SHA256').ToLower()
$dl = Join-Path $work 'libmpv-dl'
& gh release download $mpvTag --repo $Repo --pattern $mpvAsset --dir $dl --clobber
if ($LASTEXITCODE -ne 0) { throw "Cannot download $mpvAsset from release $mpvTag" }
$zip = Join-Path $dl $mpvAsset
$zipHash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
if ($zipHash -ne $mpvSha) { throw "$mpvAsset SHA-256 is $zipHash, expected $mpvSha" }
Expand-Archive -Path $zip -DestinationPath (Join-Path $src 'vendor\libmpv') -Force
foreach ($f in 'libmpv-2.dll', 'ffmpeg.exe', 'licenses\README.txt') {
    if (-not (Test-Path (Join-Path $src "vendor\libmpv\$f"))) { throw "vendor\libmpv\$f is missing from $mpvAsset" }
}

# 7. Build with signing, using the build script of that tag (its location changed over time).
$buildScript = @('windows\installer\build.ps1', 'installer\build.ps1') |
    ForEach-Object { Join-Path $src $_ } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $buildScript) { throw 'No installer\build.ps1 or windows\installer\build.ps1 in the exported tree' }
'Building and signing: first the programs and libraries, then the setup. SimplySign may ask you to confirm each signature.'
& powershell -NoProfile -ExecutionPolicy Bypass -File $buildScript -Version $Version -CertThumbprint $CertThumbprint
if ($LASTEXITCODE -ne 0) { throw 'build.ps1 failed' }

# 8. Verify the signatures.
$distDir = @('windows\installer\dist', 'installer\dist') |
    ForEach-Object { Join-Path $src $_ } | Where-Object { Test-Path (Join-Path $_ $installerName) } | Select-Object -First 1
if (-not $distDir) { throw "$installerName was not produced" }
$exe = Join-Path $distDir $installerName
$stage = Join-Path $src 'target\installer\stage'
foreach ($name in 'lanterna.exe', 'lanterna-uninstall.exe', 'libmpv-2.dll', 'ffmpeg.exe') {
    if (-not (Test-Path (Join-Path $stage $name))) { throw "Missing $stage\$name" }
}
foreach ($file in @($exe) + @(Get-PeFile $stage)) {
    $sig = Get-AuthenticodeSignature $file
    if ($sig.Status -ne 'Valid') { throw "$file signature status is $($sig.Status)" }
    if ($sig.SignerCertificate.Thumbprint -ne $CertThumbprint) { throw "$file is signed by $($sig.SignerCertificate.Thumbprint), not $CertThumbprint" }
    if (-not $sig.TimeStamperCertificate) { throw "$file has no timestamp" }
    & $signtool.FullName verify /pa /q $file
    if ($LASTEXITCODE -ne 0) { throw "signtool verify failed for $file" }
    "Signature OK: $file"
}
$size = (Get-Item $exe).Length
$hash = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()
# Decimal megabytes with a dot, as shown on the site.
$mb = ([math]::Round($size / 1e6, 1)).ToString('0.0', [cultureinfo]::InvariantCulture)

# 9. Upload.
$action = 'dry run (nothing changed on GitHub)'
if (-not $SkipUpload) {
    if (Find-Asset $release $installerName) {
        $prev = Join-Path $work 'previous'
        & gh release download $tag --repo $Repo --pattern $installerName --dir $prev --clobber
        if ($LASTEXITCODE -ne 0) { throw 'Cannot back up the current release asset' }
        "Previous asset saved in $prev"
    }
    & gh release upload $tag $exe --repo $Repo --clobber
    if ($LASTEXITCODE -ne 0) { throw 'gh release upload failed' }
    $release = Get-Release
    $asset = Find-Asset $release $installerName
    if (-not $asset) { throw "Asset $installerName is missing after the upload" }
    if ($asset.digest -ne "sha256:$hash") { throw "Uploaded asset digest is '$($asset.digest)', expected sha256:$hash" }
    $action = 'signed installer uploaded; release left as draft'

    # 10. Publish.
    if (-not $NoPublish -and $wasDraft) {
        & gh release edit $tag --repo $Repo --draft=false --latest
        if ($LASTEXITCODE -ne 0) { throw 'gh release edit failed' }
        # releases/latest is what the in-app updater reads; it can lag a few seconds behind.
        $ok = $false
        for ($try = 1; $try -le 6 -and -not $ok; $try++) {
            if ($try -gt 1) { Start-Sleep -Seconds 5 }
            # The exit code is read before the answer is parsed: an empty answer of a failed call
            # would make the parse throw and end the retries.
            $answer = (& gh api "repos/$Repo/releases/latest") -join "`n"
            if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($answer)) { continue }
            $latest = $answer | ConvertFrom-Json
            $latestAsset = @($latest.assets | Where-Object { $_.name -eq $installerName }) | Select-Object -First 1
            $ok = ($latest.tag_name -eq $tag -and $latestAsset -and $latestAsset.digest -eq "sha256:$hash")
        }
        if (-not $ok) { throw "releases/latest does not serve $tag with the signed installer (last seen: $($latest.tag_name)). Check the release on GitHub." }
        $action = 'signed installer uploaded and release published'
    } elseif (-not $wasDraft) {
        $action = 'signed installer replaced in the already published release'
    }
}

# 11. Summary.
''
"Tag commit: $commit"
"Installer:  $exe"
"Size:       $mb MB ($size bytes)"
"SHA-256:    $hash"
"Result:     $action"
"Update the size in site/index.html (data-dl-meta=`"windows`") if it changed: $mb MB"
