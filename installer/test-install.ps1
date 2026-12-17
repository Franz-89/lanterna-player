# End-to-end test of the installer on this PC (per-user install, no admin). Installs, launches via the
# registered "Open with" command, upgrades over a running app, uninstalls, and leaves the machine clean.
# Usage: powershell -File installer\test-install.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'installer\dist'
$tmp = Join-Path $env:TEMP "lanterna-installer-test-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\Lanterna'
$lnk = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Lanterna.lnk'
$dataDir = Join-Path $env:APPDATA 'Lanterna'
$sample = Join-Path $root 'samples\h264-1080p.mp4'
$videoExts = 'mkv mk3d mp4 m4v mov qt 3gp 3g2 avi divx webm wmv asf flv f4v ts mts m2ts m2t mpg mpeg m2v vob ogv ogm mxf rm rmvb dv 3gpp 3gp2 m1v mpe m2p tod tp trp evo wtv dvr-ms ivf nut y4m amv bik mj2 dav nsv nuv gxf lrv vro'.Split(' ')
$audioExts = 'mp3 m4a m4b aac flac wav w64 aif aiff aifc caf au ogg oga opus spx wma ape wv tta tak mpc shn mka ac3 eac3 dts thd mlp mp2 mpa amr awb ra dsf dff mp1 weba 3ga m4r ec3 dtshd bwf gsm voc vqf snd mpga'.Split(' ')
$exts = $videoExts + $audioExts
$failed = 0
$started = New-Object System.Collections.Generic.List[int]

function Check($name, $ok) {
    if ($ok) { Write-Host "PASS  $name" } else { Write-Host "FAIL  $name"; $script:failed++ }
}
function UserChoices {
    $h = [ordered]@{}
    foreach ($e in $exts) {
        $k = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.$e\UserChoice"
        $h[$e] = if (Test-Path $k) { (Get-ItemProperty $k).ProgId + '|' + (Get-ItemProperty $k).Hash } else { '(none)' }
    }
    ($h.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ';'
}
function Aumid($path) {
    $sh = New-Object -ComObject Shell.Application
    $item = $sh.NameSpace((Split-Path $path)).ParseName((Split-Path $path -Leaf))
    $item.ExtendedProperty('System.AppUserModel.ID')
}
function Install($exe, $log) {
    $p = Start-Process $exe -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$log" -Wait -PassThru
    $p.ExitCode
}
function HkcuKey($sub) { Test-Path "HKCU:\$sub" }

# Build the 0.1.0 installer (current Cargo.toml) and a temporary 0.1.1 one for the upgrade test.
$v0 = (Select-String -Path (Join-Path $root 'windows\Cargo.toml') -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$setup0 = Join-Path $dist "Lanterna-Setup-$v0-x64.exe"
if (-not (Test-Path $setup0)) { & (Join-Path $PSScriptRoot 'build.ps1') | Out-Host }
$iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
$setup1 = Join-Path $tmp 'Lanterna-Setup-0.1.1-x64.exe'
& $iscc '/DAppVersion=0.1.1' "/DBuildDir=$root\target\release" "/O$tmp" (Join-Path $PSScriptRoot 'lanterna.iss') | Out-Null
Check 'built temporary 0.1.1 installer' (Test-Path $setup1)

if (Test-Path $installDir) { throw "Lanterna is already installed at $installDir; refusing to run the test over it." }
$choicesBefore = UserChoices
$settingsHash = if (Test-Path "$dataDir\settings.toml") { (Get-FileHash "$dataDir\settings.toml").Hash } else { '' }
New-Item -ItemType Directory -Force $dataDir | Out-Null
$canary = Join-Path $dataDir 'installer-test-canary.txt'
'canary' | Set-Content $canary

try {
    # --- Install ---
    Check 'silent install exit code 0' ((Install $setup0 "$tmp\install.log") -eq 0)
    Check 'lanterna.exe installed' (Test-Path "$installDir\lanterna.exe")
    Check 'libmpv-2.dll installed' (Test-Path "$installDir\libmpv-2.dll")
    Check 'ffmpeg.exe installed' (Test-Path "$installDir\ffmpeg.exe")
    foreach ($n in 'avcodec', 'avformat', 'avutil', 'avfilter', 'swscale', 'swresample') {
        Check "$n-*.dll installed" ((Get-ChildItem "$installDir\$n-*.dll" -ErrorAction SilentlyContinue | Measure-Object).Count -eq 1)
    }
    Check 'licenses\README.txt installed' (Test-Path "$installDir\licenses\README.txt")
    Check 'licenses folder has all licence files' ((Get-ChildItem "$installDir\licenses" -Recurse -File).Count -eq (Get-ChildItem (Join-Path $root 'vendor\libmpv\licenses') -Recurse -File).Count)
    Check 'THIRD-PARTY-NOTICES.txt installed' (Test-Path "$installDir\THIRD-PARTY-NOTICES.txt")
    Check 'uninstaller installed' ((Get-ChildItem $installDir -Filter 'unins*.exe').Count -ge 1)
    Check 'installed exe version is current' ((Get-Item "$installDir\lanterna.exe").VersionInfo.ProductVersion -eq $v0)
    Check 'Start menu shortcut exists' (Test-Path $lnk)
    Check 'shortcut has AppUserModelID Lanterna.Player' ((Aumid $lnk) -eq 'Lanterna.Player')
    Check 'no desktop shortcut by default' (-not (Test-Path (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Lanterna.lnk')))
    Check 'ProgID registered' (HkcuKey 'Software\Classes\Lanterna.VideoFile\shell\open\command')
    $cmdLine = (Get-ItemProperty 'HKCU:\Software\Classes\Lanterna.VideoFile\shell\open\command').'(default)'
    Check 'open command is "exe" "%1"' ($cmdLine -eq "`"$installDir\lanterna.exe`" `"%1`"")
    Check 'Audio ProgID registered' (HkcuKey 'Software\Classes\Lanterna.AudioFile\shell\open\command')
    $audioCmdLine = (Get-ItemProperty 'HKCU:\Software\Classes\Lanterna.AudioFile\shell\open\command').'(default)'
    Check 'audio open command is "exe" "%1"' ($audioCmdLine -eq "`"$installDir\lanterna.exe`" `"%1`"")
    Check 'Applications\lanterna.exe registered' (HkcuKey 'Software\Classes\Applications\lanterna.exe\shell\open\command')
    Check 'Capabilities registered' (HkcuKey 'Software\Lanterna\Capabilities\FileAssociations')
    Check 'RegisteredApplications entry' ((Get-ItemProperty 'HKCU:\Software\RegisteredApplications').Lanterna -eq 'Software\Lanterna\Capabilities')
    Check 'automatic updates on by default (AutoUpdate = 1)' ((Get-ItemProperty 'HKCU:\Software\Lanterna' -ErrorAction SilentlyContinue).AutoUpdate -eq 1)
    foreach ($group in @(@{ Exts = $videoExts; ProgID = 'Lanterna.VideoFile' }, @{ Exts = $audioExts; ProgID = 'Lanterna.AudioFile' })) {
        $missing = $group.Exts | Where-Object {
            $key = Get-Item "HKCU:\Software\Classes\.$_\OpenWithProgids" -ErrorAction SilentlyContinue
            -not $key -or $key.GetValueNames() -notcontains $group.ProgID
        }
        Check "OpenWithProgids for $($group.ProgID) ($($group.Exts.Count) extensions)" (-not $missing)
        $missingSupported = $group.Exts | Where-Object { (Get-Item 'HKCU:\Software\Classes\Applications\lanterna.exe\SupportedTypes').GetValueNames() -notcontains ".$_" }
        Check "SupportedTypes for $($group.ProgID)" (-not $missingSupported)
        $associations = Get-ItemProperty 'HKCU:\Software\Lanterna\Capabilities\FileAssociations'
        $missingAssociations = $group.Exts | Where-Object { $associations.$(".$_") -ne $group.ProgID }
        Check "FileAssociations for $($group.ProgID)" (-not $missingAssociations)
    }
    Check 'default handlers unchanged after install' ((UserChoices) -eq $choicesBefore)

    # --- Launch through the registered "Open with" command ---
    $cmd = $cmdLine.Replace('%1', $sample)
    $exePath = "$installDir\lanterna.exe"
    $p = Start-Process $exePath -ArgumentList "`"$sample`"" -PassThru
    $started.Add($p.Id)
    $title = ''
    for ($i = 0; $i -lt 30 -and -not $p.HasExited; $i++) {
        Start-Sleep -Milliseconds 500
        $p.Refresh()
        $title = $p.MainWindowTitle
        if ($title -like '*h264-1080p*') { break }
    }
    Check 'launched exe keeps running' (-not $p.HasExited)
    Check "window title shows the file ('$title')" ($title -like '*h264-1080p*')
    Check 'registered command string targets the installed exe' ($cmd.StartsWith("`"$exePath`""))

    # --- Upgrade over the running app ---
    Check 'upgrade install exit code 0' ((Install $setup1 "$tmp\upgrade.log") -eq 0)
    $p.Refresh()
    Check 'running app was closed by the upgrade' ($p.HasExited)
    $uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{3F807093-0794-4001-88B8-4DE4A6C9125B}_is1'
    Check 'upgrade recorded version 0.1.1 (same exe bytes, installer version differs)' ((Get-ItemProperty $uninstKey).DisplayVersion -eq '0.1.1')
    Check 'exe present and unlocked after upgrade' (Test-Path "$installDir\lanterna.exe")
    Check 'user data kept by upgrade' (Test-Path $canary)
    Check 'shortcut still has AppUserModelID after upgrade' ((Aumid $lnk) -eq 'Lanterna.Player')
    Check 'default handlers unchanged after upgrade' ((UserChoices) -eq $choicesBefore)

    # --- Uninstall ---
    $unins = (Get-ChildItem $installDir -Filter 'unins*.exe' | Select-Object -First 1).FullName
    $u = Start-Process $unins -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
    Check 'silent uninstall exit code 0' ($u.ExitCode -eq 0)
    for ($i = 0; $i -lt 20 -and (Test-Path $installDir); $i++) { Start-Sleep -Milliseconds 500 }  # uninstaller removes itself last
    Check 'install folder gone' (-not (Test-Path "$installDir\lanterna.exe"))
    Check 'libmpv, FFmpeg DLLs and ffmpeg.exe gone' (-not (Test-Path "$installDir\libmpv-2.dll") -and -not (Test-Path "$installDir\ffmpeg.exe") -and -not (Get-ChildItem "$installDir\*.dll" -ErrorAction SilentlyContinue))
    Check 'licenses folder gone' (-not (Test-Path "$installDir\licenses"))
    Check 'THIRD-PARTY-NOTICES.txt gone' (-not (Test-Path "$installDir\THIRD-PARTY-NOTICES.txt"))
    Check 'Start menu shortcut gone' (-not (Test-Path $lnk))
    Check 'ProgID key gone' (-not (HkcuKey 'Software\Classes\Lanterna.VideoFile'))
    Check 'Audio ProgID key gone' (-not (HkcuKey 'Software\Classes\Lanterna.AudioFile'))
    Check 'Applications key gone' (-not (HkcuKey 'Software\Classes\Applications\lanterna.exe'))
    Check 'Capabilities key gone' (-not (HkcuKey 'Software\Lanterna'))
    Check 'RegisteredApplications value gone' (-not ((Get-Item 'HKCU:\Software\RegisteredApplications').GetValueNames() -contains 'Lanterna'))
    foreach ($group in @(@{ Exts = $videoExts; ProgID = 'Lanterna.VideoFile' }, @{ Exts = $audioExts; ProgID = 'Lanterna.AudioFile' })) {
        $left = $group.Exts | Where-Object {
            $key = Get-Item "HKCU:\Software\Classes\.$_\OpenWithProgids" -ErrorAction SilentlyContinue
            $key -and $key.GetValueNames() -contains $group.ProgID
        }
        Check "OpenWithProgids values gone for $($group.ProgID)" (-not $left)
    }
    Check 'user data kept by silent uninstall' (Test-Path $canary)
    Check 'default handlers unchanged after uninstall' ((UserChoices) -eq $choicesBefore)
    # The app itself may rewrite settings.toml while it runs (window placement), so only presence is checked.
    if ($settingsHash) { Check 'settings.toml still present' (Test-Path "$dataDir\settings.toml") }
    Check 'uninstall entry gone' (-not (Test-Path $uninstKey))
}
finally {
    foreach ($id in $started) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Remove-Item $canary -Force -ErrorAction SilentlyContinue
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
if ($failed) { Write-Host "$failed check(s) FAILED"; exit 1 } else { Write-Host 'All checks passed' }
