# End-to-end test of the Rust installer. EVERYTHING runs inside `--test-root` sandboxes below the
# temp folder: the install folder, Start menu, desktop, user data and the registry
# (HKCU\Software\LanternaSetupTest\<id>) are private, so a Lanterna installed on this PC is never touched.
# Scenarios: install, launch via the registered command, upgrade over a running app, silent switch
# compatibility, preserved choices, the command line and its PATH entry, uninstall, migration from an Inno Setup 0.2.0 layout, and an
# unrelated file in the install folder.
# Usage: powershell -File windows\installer\test-install.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. "$PSScriptRoot\Version.ps1"
$dist = Join-Path $root 'windows\installer\dist'
$tmp = Join-Path $env:TEMP "lanterna-installer-test-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
$sample = Join-Path $root 'samples\h264-1080p.mp4'
$failed = 0
$total = 0
$started = New-Object System.Collections.Generic.List[int]
$sandboxIds = New-Object System.Collections.Generic.List[string]

# Extensions come from the same lists the installer registers.
function ExtList($name, $file = 'core\src\media\formats.rs', $pattern = "$name`: &\[&str\] = &\[(.*?)\];") {
    $source = Get-Content (Join-Path $root $file) -Raw
    $list = [regex]::Matches([regex]::Match($source, $pattern, 'Singleline').Groups[1].Value, '"([^"]+)"')
    # An empty list would make every check on it pass.
    if ($list.Count -eq 0) { throw "Cannot read $name from $file" }
    $list | ForEach-Object { $_.Groups[1].Value }
}
$videoExts = @(ExtList 'VIDEO_EXTENSIONS')
$audioExts = @(ExtList 'AUDIO_EXTENSIONS')
$video360Exts = @('insv', 'osv')
$videoExts = @($videoExts | Where-Object { $video360Exts -notcontains $_ })
$image360Exts = @('insp')
$imageExts = @(ExtList 'IMAGE_EXTENSIONS' 'core\src\image\format.rs' 'image_extensions! \{(.*?)\n\}' | Where-Object { $image360Exts -notcontains $_ })
$modelExts = @(ExtList 'EXTENSIONS' 'core\src\model3d\format.rs')
$exts = $videoExts + $video360Exts + $audioExts + $imageExts + $image360Exts + $modelExts
# Files another program edits are offered in "Open with" only, not on the Default apps page.
$openWithOnly = @('svg', 'svgz', 'psd', 'blend')

function Check($name, $ok) {
    $script:total++
    if ($ok) { Write-Host "PASS  $name" } else { Write-Host "FAIL  $name"; $script:failed++ }
}
function UserChoices {
    $h = [ordered]@{}
    foreach ($e in $exts) {
        $k = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.$e\UserChoice"
        $h[$e] = if (Test-Path -LiteralPath $k) { (Get-ItemProperty -LiteralPath $k).ProgId + '|' + (Get-ItemProperty -LiteralPath $k).Hash } else { '(none)' }
    }
    ($h.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ';'
}
function Aumid($path) {
    $sh = New-Object -ComObject Shell.Application
    $item = $sh.NameSpace((Split-Path $path)).ParseName((Split-Path $path -Leaf))
    $item.ExtendedProperty('System.AppUserModel.ID')
}

# A sandbox: a test root with its private registry prefix. The ID file is written here, so the
# registry prefix is known (and can be seeded and cleaned) without asking the installer.
function New-Sandbox($name) {
    $dir = Join-Path $tmp $name
    New-Item -ItemType Directory -Force $dir | Out-Null
    $id = 'lanterna-test-' + [guid]::NewGuid().ToString('N').Substring(0, 12)
    Set-Content -Path (Join-Path $dir 'registry-id.txt') -Value $id -NoNewline -Encoding ascii
    $sandboxIds.Add($id)
    [pscustomobject]@{
        Root = $dir; Id = $id
        Hive = "HKCU:\Software\LanternaSetupTest\$id"
        Install = Join-Path $dir 'Programs\Lanterna'
        StartLnk = Join-Path $dir 'StartMenu\Lanterna.lnk'
        DesktopLnk = Join-Path $dir 'Desktop\Lanterna.lnk'
        Data = Join-Path $dir 'AppData\Lanterna'
    }
}
function Reg($sb, $sub) { "$($sb.Hive)\$sub" }
function RegExists($sb, $sub) { Test-Path -LiteralPath (Reg $sb $sub) }
function RegValue($sb, $sub, $name) {
    $k = Reg $sb $sub
    if (-not (Test-Path -LiteralPath $k)) { return $null }
    (Get-ItemProperty -LiteralPath $k -ErrorAction SilentlyContinue).$name
}
function RegNames($sb, $sub) {
    $k = Get-Item -LiteralPath (Reg $sb $sub) -ErrorAction SilentlyContinue
    if ($k) { $k.GetValueNames() } else { @() }
}
function RegSet($sb, $sub, $name, $value, $type = 'String') {
    $k = Reg $sb $sub
    if (-not (Test-Path -LiteralPath $k)) { New-Item -Path $k -Force | Out-Null }
    if ($name -eq '') { $name = '(default)' }
    New-ItemProperty -LiteralPath $k -Name $name -Value $value -PropertyType $type -Force | Out-Null
}
$uninstallSub = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Lanterna'
$innoSub = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{3F807093-0794-4001-88B8-4DE4A6C9125B}_is1'

function Run-Setup($sb, $exe, $extra = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-'), $logName = 'setup.log', $workDir = $null) {
    $argList = @('--test-root', "`"$($sb.Root)`"") + $extra + @("`"/LOG=$($sb.Root)\$logName`"")
    $params = @{ FilePath = $exe; ArgumentList = $argList; Wait = $true; PassThru = $true }
    if ($workDir) { $params.WorkingDirectory = $workDir }
    (Start-Process @params).ExitCode
}
# The uninstaller copies itself to the sandbox temp folder and exits: wait for the folder to go.
function Run-Uninstall($sb, $extra = @('/VERYSILENT')) {
    $unins = Join-Path $sb.Install 'lanterna-uninstall.exe'
    $argList = @('--test-root', "`"$($sb.Root)`"") + $extra
    $code = (Start-Process $unins -ArgumentList $argList -Wait -PassThru).ExitCode
    for ($i = 0; $i -lt 80 -and (Test-Path -LiteralPath (Join-Path $sb.Install 'lanterna.exe')); $i++) { Start-Sleep -Milliseconds 500 }
    for ($i = 0; $i -lt 40 -and (Test-Path -LiteralPath (Join-Path $sb.Install 'lanterna-uninstall.exe')); $i++) { Start-Sleep -Milliseconds 500 }
    $code
}
function NoLeftovers($sb) {
    -not (Get-ChildItem (Split-Path $sb.Install) -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^Lanterna\.(old|failed)-' })
}
# The user's PATH of the sandbox, as written (variables not expanded), and the type it has.
function UserPath($sb) {
    $k = Get-Item -LiteralPath (Reg $sb 'Environment') -ErrorAction SilentlyContinue
    if (-not $k) { return $null }
    $k.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
}
function UserPathKind($sb) { (Get-Item -LiteralPath (Reg $sb 'Environment')).GetValueKind('Path') }
# One second of silence, as a 16-bit mono WAV.
function New-Wav($path) {
    $rate = 8000
    $w = New-Object System.IO.BinaryWriter([System.IO.File]::Create($path))
    try {
        $w.Write([char[]]'RIFF'); $w.Write([int](36 + 2 * $rate)); $w.Write([char[]]'WAVEfmt ')
        $w.Write([int]16); $w.Write([int16]1); $w.Write([int16]1)
        $w.Write([int]$rate); $w.Write([int](2 * $rate)); $w.Write([int16]2); $w.Write([int16]16)
        $w.Write([char[]]'data'); $w.Write([int](2 * $rate)); $w.Write((New-Object byte[] (2 * $rate)))
    } finally { $w.Dispose() }
}
function Start-App($sb, $profile) {
    $p = Start-Process (Join-Path $sb.Install 'lanterna.exe') -ArgumentList '--profile-dir', "`"$profile`"", "`"$sample`"" -PassThru
    $started.Add($p.Id)
    $p
}

# Build the installers: the current version and a temporary newer one for the upgrade test.
$v0 = Get-LanternaVersion $root
$v1 = "$(1 + ([version]($v0 -replace '-.*')).Major).0.0"
$setup0 = Join-Path $dist (Get-InstallerName $v0)
if (-not (Test-Path $setup0)) { & (Join-Path $PSScriptRoot 'build.ps1') | Out-Host }
$v1Dir = Join-Path $tmp 'v1'
& (Join-Path $PSScriptRoot 'build.ps1') -Version $v1 -OutDir $v1Dir | Out-Host
$setup1 = Join-Path $v1Dir (Get-InstallerName $v1)
Check "built temporary $v1 installer" (Test-Path $setup1)

$choicesBefore = UserChoices
$realUninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lanterna'
$realUninstallBefore = Test-Path -LiteralPath $realUninstall
try {
    # ================= Scenario 1: install, launch, upgrade, uninstall =================
    $sb = New-Sandbox 'main'
    # Foreign data that must survive: another program's .mkv key, and its OpenWithProgids value.
    RegSet $sb 'Software\Classes\.mkv' '' 'Foreign.MkvFile'
    RegSet $sb 'Software\Classes\.mp4\OpenWithProgids' 'Foreign.Mp4File' ''
    New-Item -ItemType Directory -Force $sb.Data | Out-Null
    $canary = Join-Path $sb.Data 'installer-test-canary.txt'
    'canary' | Set-Content $canary
    # A PATH with a variable, which must stay as written.
    $pathBefore = '%USERPROFILE%\lanterna-test-tools;C:\lanterna-test-other'
    RegSet $sb 'Environment' 'Path' $pathBefore 'ExpandString'
    $realPathBefore = [Environment]::GetEnvironmentVariable('Path', 'User')

    # --- Install (Inno-compatible silent switches) ---
    Check 'silent install exit code 0 (/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-)' ((Run-Setup $sb $setup0) -eq 0)
    $installDir = $sb.Install
    Check 'lanterna.exe installed' (Test-Path "$installDir\lanterna.exe")
    Check 'no Lanterna.old-* or .failed-* next to the install folder after install' (NoLeftovers $sb)
    Check 'libmpv-2.dll installed' (Test-Path "$installDir\libmpv-2.dll")
    Check 'FFmpeg DLLs and ffmpeg.exe installed (TV casting)' ((Test-Path "$installDir\ffmpeg.exe") -and ((Get-ChildItem "$installDir\av*-*.dll", "$installDir\sw*-*.dll" -ErrorAction SilentlyContinue).Count -eq 6))
    Check 'licenses\README.txt installed' (Test-Path "$installDir\licenses\README.txt")
    Check 'licenses folder has all licence files (libmpv and the icons)' ((Get-ChildItem "$installDir\licenses" -Recurse -File).Count -eq 1 + (Get-ChildItem (Join-Path $root 'vendor\libmpv\licenses') -Recurse -File).Count)
    Check 'THIRD-PARTY-NOTICES.txt installed' (Test-Path "$installDir\THIRD-PARTY-NOTICES.txt")
    Check 'uninstaller installed' (Test-Path "$installDir\lanterna-uninstall.exe")
    Check 'installed exe version is current' ((Get-Item "$installDir\lanterna.exe").VersionInfo.ProductVersion -eq $v0)
    Check 'uninstall entry shows the installed version' ((RegValue $sb $uninstallSub 'DisplayVersion') -eq $v0)
    Check 'uninstall entry points at the uninstaller' ((RegValue $sb $uninstallSub 'UninstallString') -eq "`"$installDir\lanterna-uninstall.exe`"")
    Check 'sandbox is private: the real Uninstall\Lanterna key was not created or removed' ((Test-Path -LiteralPath $realUninstall) -eq $realUninstallBefore)
    Check 'Start menu shortcut exists' (Test-Path $sb.StartLnk)
    Check 'shortcut has AppUserModelID Lanterna.Player' ((Aumid $sb.StartLnk) -eq 'Lanterna.Player')
    Check 'no desktop shortcut by default' (-not (Test-Path $sb.DesktopLnk))
    Check 'ProgID registered' (RegExists $sb 'Software\Classes\Lanterna.VideoFile\shell\open\command')
    $cmdLine = RegValue $sb 'Software\Classes\Lanterna.VideoFile\shell\open\command' '(default)'
    Check 'open command is "exe" "%1"' ($cmdLine -eq "`"$installDir\lanterna.exe`" `"%1`"")
    Check 'Audio ProgID registered' (RegExists $sb 'Software\Classes\Lanterna.AudioFile\shell\open\command')
    $audioCmdLine = RegValue $sb 'Software\Classes\Lanterna.AudioFile\shell\open\command' '(default)'
    Check 'audio open command is "exe" "%1"' ($audioCmdLine -eq "`"$installDir\lanterna.exe`" `"%1`"")
    Check 'Image ProgID registered' (RegExists $sb 'Software\Classes\Lanterna.ImageFile\shell\open\command')
    Check 'image open command is "exe" "%1"' ((RegValue $sb 'Software\Classes\Lanterna.ImageFile\shell\open\command' '(default)') -eq "`"$installDir\lanterna.exe`" `"%1`"")
    Check 'Model ProgID registered' (RegExists $sb 'Software\Classes\Lanterna.ModelFile\shell\open\command')
    Check 'model open command is "exe" "%1"' ((RegValue $sb 'Software\Classes\Lanterna.ModelFile\shell\open\command' '(default)') -eq "`"$installDir\lanterna.exe`" `"%1`"")
    Check 'Applications\lanterna.exe registered' (RegExists $sb 'Software\Classes\Applications\lanterna.exe\shell\open\command')
    Check 'Capabilities registered' (RegExists $sb 'Software\Lanterna\Capabilities\FileAssociations')
    Check 'RegisteredApplications entry' ((RegValue $sb 'Software\RegisteredApplications' 'Lanterna') -eq 'Software\Lanterna\Capabilities')
    Check 'automatic updates on by default (AutoUpdate = 1)' ((RegValue $sb 'Software\Lanterna' 'AutoUpdate') -eq 1)
    Check 'Language value written' (-not [string]::IsNullOrEmpty((RegValue $sb 'Software\Lanterna' 'Language')))
    foreach ($group in @(@{ Exts = $videoExts; ProgID = 'Lanterna.VideoFile' }, @{ Exts = $video360Exts; ProgID = 'Lanterna.Video360File' }, @{ Exts = $audioExts; ProgID = 'Lanterna.AudioFile' }, @{ Exts = $imageExts; ProgID = 'Lanterna.ImageFile' }, @{ Exts = $image360Exts; ProgID = 'Lanterna.Image360File' }, @{ Exts = $modelExts; ProgID = 'Lanterna.ModelFile' })) {
        $missing = $group.Exts | Where-Object { (RegNames $sb "Software\Classes\.$_\OpenWithProgids") -notcontains $group.ProgID }
        Check "OpenWithProgids for $($group.ProgID) ($($group.Exts.Count) extensions)" (-not $missing)
        $supported = RegNames $sb 'Software\Classes\Applications\lanterna.exe\SupportedTypes'
        Check "SupportedTypes for $($group.ProgID)" (-not ($group.Exts | Where-Object { $supported -notcontains ".$_" }))
        $offered = $group.Exts | Where-Object { $openWithOnly -notcontains $_ }
        $missingAssociations = $offered | Where-Object { (RegValue $sb 'Software\Lanterna\Capabilities\FileAssociations' ".$_") -ne $group.ProgID }
        Check "FileAssociations for $($group.ProgID)" (-not $missingAssociations)
    }
    Check 'default handlers unchanged after install' ((UserChoices) -eq $choicesBefore)
    Check 'foreign .mkv key and OpenWithProgids value untouched by install' (
        ((RegValue $sb 'Software\Classes\.mkv' '(default)') -eq 'Foreign.MkvFile') -and ((RegNames $sb 'Software\Classes\.mp4\OpenWithProgids') -contains 'Foreign.Mp4File'))

    # --- The command line ---
    $command = "$installDir\bin\lanterna.exe"
    $pathAfter = "$pathBefore;$installDir\bin"
    Check 'bin\lanterna.exe installed' (Test-Path $command)
    Check 'command version is current' ((Get-Item $command).VersionInfo.ProductVersion -eq $v0)
    Check 'command folder added to the PATH, the rest unchanged' ((UserPath $sb) -ceq $pathAfter)
    Check 'PATH keeps its type' ((UserPathKind $sb) -eq 'ExpandString')
    Check 'the real PATH of the user is untouched' ([Environment]::GetEnvironmentVariable('Path', 'User') -ceq $realPathBefore)
    $versionText = (& $command --version | Out-String).Trim()
    Check "bin\lanterna.exe --version ('$versionText')" ($LASTEXITCODE -eq 0 -and $versionText -eq "lanterna $v0")
    $wav = Join-Path $tmp 'silence.wav'
    New-Wav $wav
    $converted = Join-Path $tmp 'converted'
    & $command convert $wav --to mp3 --out $converted --profile-dir (Join-Path $tmp 'profile-cli') | Out-Host
    Check 'bin\lanterna.exe convert makes an MP3 with the installed libmpv' ($LASTEXITCODE -eq 0 -and (Get-Item "$converted\silence.mp3" -ErrorAction SilentlyContinue).Length -gt 0)

    # An unrelated file in the install folder must survive upgrade and uninstall.
    $stray = Join-Path $installDir 'my-notes.txt'
    'keep me' | Set-Content $stray

    # --- Launch through the registered "Open with" command ---
    $exePath = "$installDir\lanterna.exe"
    $profile = Join-Path $tmp 'profile-main'
    New-Item -ItemType Directory -Force $profile | Out-Null
    $p = Start-App $sb $profile
    $title = ''
    for ($i = 0; $i -lt 30 -and -not $p.HasExited; $i++) {
        Start-Sleep -Milliseconds 500
        $p.Refresh()
        $title = $p.MainWindowTitle
        if ($title -like '*h264-1080p*') { break }
    }
    Check 'launched exe keeps running' (-not $p.HasExited)
    Check "window title shows the file ('$title')" ($title -like '*h264-1080p*')
    Check 'registered command string targets the installed exe' ($cmdLine.Replace('%1', $sample).StartsWith("`"$exePath`""))

    # --- Preserved choices: the user switched automatic updates off ---
    RegSet $sb 'Software\Lanterna' 'AutoUpdate' 0 'DWord'

    # --- Upgrade over the running app ---
    # Like the real updater: the app started from the Start menu shortcut, whose working folder is the install folder, launches the installer.
    Check 'upgrade install exit code 0 (started with the install folder as working directory)' ((Run-Setup $sb $setup1 @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-') 'upgrade.log' $installDir) -eq 0)
    for ($i = 0; $i -lt 20 -and -not $p.HasExited; $i++) { Start-Sleep -Milliseconds 500; $p.Refresh() }
    Check 'running app was closed by the upgrade (Restart Manager)' ($p.HasExited)
    Check "upgrade recorded version $v1 (same exe bytes, installer version differs)" ((RegValue $sb $uninstallSub 'DisplayVersion') -eq $v1)
    Check 'exe present and unlocked after upgrade' (Test-Path "$installDir\lanterna.exe")
    Check 'user data kept by upgrade' (Test-Path $canary)
    Check 'the upgrade does not add the PATH entry twice' ((UserPath $sb) -ceq $pathAfter)
    Check 'unrelated file in the install folder survives the upgrade' (Test-Path $stray)
    Check 'shortcut still has AppUserModelID after upgrade' ((Aumid $sb.StartLnk) -eq 'Lanterna.Player')
    Check 'AutoUpdate = 0 stays 0 after upgrade' ((RegValue $sb 'Software\Lanterna' 'AutoUpdate') -eq 0)
    Check 'desktop shortcut absent stays absent after upgrade' (-not (Test-Path $sb.DesktopLnk))
    Check 'no Lanterna.old-* or .failed-* next to the install folder after update' (NoLeftovers $sb)
    Check 'default handlers unchanged after upgrade' ((UserChoices) -eq $choicesBefore)

    # --- Uninstall ---
    Check 'silent uninstall exit code 0' ((Run-Uninstall $sb) -eq 0)
    Check 'no Lanterna.old-* or .failed-* next to the install folder after uninstall' (NoLeftovers $sb)
    Check 'lanterna.exe gone' (-not (Test-Path "$installDir\lanterna.exe"))
    Check 'command line and its folder gone' (-not (Test-Path "$installDir\bin"))
    Check 'PATH is as it was before the install' ((UserPath $sb) -ceq $pathBefore -and (UserPathKind $sb) -eq 'ExpandString')
    Check 'licenses folder gone' (-not (Test-Path "$installDir\licenses"))
    Check 'THIRD-PARTY-NOTICES.txt gone' (-not (Test-Path "$installDir\THIRD-PARTY-NOTICES.txt"))
    Check 'uninstaller gone' (-not (Test-Path "$installDir\lanterna-uninstall.exe"))
    Check 'unrelated file survives the uninstall' (Test-Path $stray)
    Check 'Start menu shortcut gone' (-not (Test-Path $sb.StartLnk))
    Check 'ProgID key gone' (-not (RegExists $sb 'Software\Classes\Lanterna.VideoFile'))
    Check 'Audio ProgID key gone' (-not (RegExists $sb 'Software\Classes\Lanterna.AudioFile'))
    Check 'Image ProgID key gone' (-not (RegExists $sb 'Software\Classes\Lanterna.ImageFile'))
    Check 'Model ProgID key gone' (-not (RegExists $sb 'Software\Classes\Lanterna.ModelFile'))
    Check 'Applications key gone' (-not (RegExists $sb 'Software\Classes\Applications\lanterna.exe'))
    Check 'Capabilities key gone' (-not (RegExists $sb 'Software\Lanterna'))
    Check 'RegisteredApplications value gone' ((RegNames $sb 'Software\RegisteredApplications') -notcontains 'Lanterna')
    foreach ($group in @(@{ Exts = $videoExts; ProgID = 'Lanterna.VideoFile' }, @{ Exts = $video360Exts; ProgID = 'Lanterna.Video360File' }, @{ Exts = $audioExts; ProgID = 'Lanterna.AudioFile' }, @{ Exts = $imageExts; ProgID = 'Lanterna.ImageFile' }, @{ Exts = $image360Exts; ProgID = 'Lanterna.Image360File' }, @{ Exts = $modelExts; ProgID = 'Lanterna.ModelFile' })) {
        $left = $group.Exts | Where-Object { (RegNames $sb "Software\Classes\.$_\OpenWithProgids") -contains $group.ProgID }
        Check "OpenWithProgids values gone for $($group.ProgID)" (-not $left)
    }
    Check '.ext keys of other programs kept (.mkv and foreign OpenWithProgids value)' (
        ((RegValue $sb 'Software\Classes\.mkv' '(default)') -eq 'Foreign.MkvFile') -and ((RegNames $sb 'Software\Classes\.mp4\OpenWithProgids') -contains 'Foreign.Mp4File'))
    Check 'user data kept by silent uninstall' (Test-Path $canary)
    Check 'default handlers unchanged after uninstall' ((UserChoices) -eq $choicesBefore)
    Check 'uninstall entry gone' (-not (RegExists $sb $uninstallSub))

    # ================= Scenario 2: migration from an Inno Setup 0.2.0 layout =================
    $sb2 = New-Sandbox 'inno'
    $dir2 = $sb2.Install
    New-Item -ItemType Directory -Force "$dir2\licenses", (Split-Path $sb2.DesktopLnk) | Out-Null
    foreach ($f in 'lanterna.exe', 'libmpv-2.dll', 'unins000.exe', 'unins000.dat', 'THIRD-PARTY-NOTICES.txt', 'licenses\README.txt') {
        Set-Content -Path "$dir2\$f" -Value 'inno'
    }
    Set-Content -Path "$dir2\unrelated-inno-neighbour.txt" -Value 'not ours'
    Set-Content -Path $sb2.DesktopLnk -Value 'old shortcut'
    New-Item -ItemType Directory -Force (Split-Path $sb2.StartLnk) | Out-Null
    Set-Content -Path $sb2.StartLnk -Value 'old inno start menu shortcut'
    RegSet $sb2 $innoSub 'InstallLocation' ($dir2 + '\')
    RegSet $sb2 $innoSub 'DisplayName' 'Lanterna'
    RegSet $sb2 $innoSub 'UninstallString' "`"$dir2\unins000.exe`""
    RegSet $sb2 'Software\Lanterna' 'AutoUpdate' 0 'DWord'
    RegSet $sb2 'Software\Lanterna' 'Language' 'it'
    Check 'Inno migration: silent install over the Inno layout exit code 0' ((Run-Setup $sb2 $setup0 @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-') 'migrate.log') -eq 0)
    Check 'Inno migration: Inno uninstaller files retired' (-not ((Test-Path "$dir2\unins000.exe") -or (Test-Path "$dir2\unins000.dat")))
    Check 'Inno migration: Inno uninstall entry gone' (-not (RegExists $sb2 $innoSub))
    Check 'Inno migration: new uninstall entry present' ((RegValue $sb2 $uninstallSub 'DisplayVersion') -eq $v0)
    Check 'Inno migration: real lanterna.exe replaced the old file' ((Get-Item "$dir2\lanterna.exe").Length -gt 1000)
    Check 'Inno migration: new uninstaller present' (Test-Path "$dir2\lanterna-uninstall.exe")
    Check 'Inno migration: unrelated file in the folder survives' (Test-Path "$dir2\unrelated-inno-neighbour.txt")
    Check 'Inno migration: AutoUpdate = 0 kept' ((RegValue $sb2 'Software\Lanterna' 'AutoUpdate') -eq 0)
    Check 'Inno migration: Language kept' ((RegValue $sb2 'Software\Lanterna' 'Language') -eq 'it')
    Check 'Inno migration: existing desktop shortcut kept and recreated' ((Test-Path $sb2.DesktopLnk) -and ((Aumid $sb2.DesktopLnk) -eq 'Lanterna.Player'))
    Check 'Inno migration: Start menu shortcut is now Lanterna''s own' ((Test-Path $sb2.StartLnk) -and ((Aumid $sb2.StartLnk) -eq 'Lanterna.Player'))
    Check 'Inno migration: no Lanterna.old-* or .failed-* left after the migration' (NoLeftovers $sb2)
    Check 'Inno migration: uninstall leaves the unrelated file and removes the program' ((Run-Uninstall $sb2) -eq 0 -and (Test-Path "$dir2\unrelated-inno-neighbour.txt") -and -not (Test-Path "$dir2\lanterna.exe"))
    Check 'Inno migration: desktop shortcut removed by uninstall' (-not (Test-Path $sb2.DesktopLnk))
    Check 'Inno migration: Start menu shortcut removed by uninstall (no dangling Inno shortcut)' (-not (Test-Path $sb2.StartLnk))
    Check 'Inno migration: no Lanterna.old-* or .failed-* left after the uninstall' (NoLeftovers $sb2)

    # ================= Scenario 3: other Inno switches =================
    $sb3 = New-Sandbox 'switches'
    Check 'switches: /SILENT /LANG=it exit code 0' ((Run-Setup $sb3 $setup0 @('/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', '/LANG=it') 'switches.log') -eq 0)
    Check 'switches: /LANG=it recorded as the language' ((RegValue $sb3 'Software\Lanterna' 'Language') -eq 'it')
    Check 'switches: uninstaller removes it' ((Run-Uninstall $sb3 @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')) -eq 0 -and -not (Test-Path "$($sb3.Install)\lanterna.exe"))

    # ================= Scenario 4: a locked leftover never fails setup or uninstall =================
    $sb4 = New-Sandbox 'locked'
    Check 'locked leftover: install exit code 0' ((Run-Setup $sb4 $setup0) -eq 0)
    $left = Join-Path (Split-Path $sb4.Install) 'Lanterna.old-0123456789abcdef0123456789abcdef'
    New-Item -ItemType Directory -Force $left | Out-Null
    Set-Content -Path "$left\install-manifest.json" -Value '{}'
    $hold = [System.IO.File]::Open("$left\install-manifest.json", 'Open', 'Read', 'Read')
    try {
        Check 'locked leftover: uninstall still succeeds (exit code 0)' ((Run-Uninstall $sb4) -eq 0)
        Check 'locked leftover: program removed anyway' (-not (Test-Path "$($sb4.Install)\lanterna.exe"))
        Check 'locked leftover: uninstall entry gone' (-not (RegExists $sb4 $uninstallSub))
    } finally { $hold.Dispose() }
    Check 'locked leftover: the next setup cleans it' ((Run-Setup $sb4 $setup0) -eq 0 -and -not (Test-Path $left))
    Check 'locked leftover: final uninstall exit code 0' ((Run-Uninstall $sb4) -eq 0)
}
finally {
    foreach ($id in $started) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    foreach ($id in $sandboxIds) {
        Remove-Item -LiteralPath "HKCU:\Software\LanternaSetupTest\$id" -Recurse -Force -ErrorAction SilentlyContinue
    }
    # The parent key goes only when no other test run uses it.
    $parent = 'HKCU:\Software\LanternaSetupTest'
    if ((Test-Path $parent) -and -not (Get-ChildItem $parent -ErrorAction SilentlyContinue)) { Remove-Item $parent -Force -ErrorAction SilentlyContinue }
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
$passed = $total - $failed
if ($failed) { Write-Host "$failed of $total check(s) FAILED"; exit 1 } else { Write-Host "All checks passed ($passed/$total)" }
