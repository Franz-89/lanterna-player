# Real-input verification of phase 3.B: context menu, Picture-in-Picture, settings panel, subtitle loading,
# single instance, media keys / now playing, taskbar thumbnail buttons and the error OSD duration.
# Screenshots go to tools\screenshots\3b. Uses throw-away profile directories and only touches its own windows.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples")
. "$PSScriptRoot\Input.ps1"
. "$PSScriptRoot\Smtc.ps1"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class W3 {
  [StructLayout(LayoutKind.Sequential)] public struct Rc { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, uint b, ref Rc r, uint f);
}
"@
$shots = "$PSScriptRoot\screenshots\3b"; New-Item -ItemType Directory -Force $shots | Out-Null
function Fresh-Profile($n) { $p = "$env:TEMP\lanterna-3b-$n"; Remove-Item $p -Recurse -Force -ErrorAction SilentlyContinue; $p }
function Topmost($h) { (([W3]::GetWindowLong([IntPtr]$h, -20)) -band 8) -ne 0 }
function Menu($h, [int[]]$keys) { RightClick-Client $h 700 500; Start-Sleep -Milliseconds 500; foreach ($k in $keys) { Press $k } }
$DOWN = 0x28; $RIGHT = 0x27; $ENTER = 0x0D; $ESC = 0x1B

# ------------------------------------------------------------------ menu, PiP, topmost, settings
$prof = Fresh-Profile "a"
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "`"$Sample\multi-audio-subs.mkv`"")
$h = $app.Hwnd
try {
  if ($h -eq [IntPtr]::Zero) { Check "window appears" $false; return }
  [void](Focus-Win $h); Start-Sleep -Milliseconds 2500
  "--- context menu"
  RightClick-Client $h 700 500; Start-Sleep -Milliseconds 600
  Press $DOWN; Press $DOWN; Press $RIGHT; Start-Sleep -Milliseconds 300
  Shot $h "$shots\10-menu-subtitles.png"; Press $ESC; Press $ESC; Start-Sleep -Milliseconds 300
  Menu $h @($DOWN, $DOWN, $DOWN, $RIGHT, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN)   # Velocità > 2x
  Start-Sleep -Milliseconds 200; Shot $h "$shots\11-menu-speed.png"; Press $ENTER; Start-Sleep -Milliseconds 500
  Shot $h "$shots\12-speed-osd.png"
  Menu $h @($DOWN, $DOWN, $DOWN, $RIGHT, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN)   # reopen: the 2x radio must be checked
  Shot $h "$shots\13-menu-speed-checked.png"; Press $ESC; Press $ESC; Start-Sleep -Milliseconds 300
  Menu $h @($DOWN, $DOWN, $DOWN, $DOWN, $RIGHT, $DOWN, $DOWN, $ENTER)         # aspect 4:3
  Start-Sleep -Milliseconds 500; Shot $h "$shots\14-aspect-43.png"
  Menu $h @($DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $ENTER)                         # always on top
  Start-Sleep -Milliseconds 400
  Check "always on top from the menu" (Topmost $h)
  Menu $h @($DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $ENTER); Start-Sleep -Milliseconds 400
  Check "always on top toggled off" (-not (Topmost $h))
  Menu $h @($DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $ENTER)                         # on again, to start PiP from a topmost window
  Start-Sleep -Milliseconds 300

  "--- picture-in-picture"
  $before = Get-WinRect $h
  Letter 'I'; Start-Sleep -Milliseconds 900
  $r = Get-WinRect $h; $s = [NI]::GetDpiForWindow([IntPtr]$h) / 96.0
  "pip rect $($r.L),$($r.T) $($r.R - $r.L)x$($r.B - $r.T) scale $s"
  Check "pip width is ~400 dip" ([Math]::Abs(($r.R - $r.L) - 400 * $s) -le 2)
  Check "pip keeps the 4:3 aspect" ([Math]::Abs((($r.R - $r.L) / ($r.B - $r.T)) - 4 / 3) -lt 0.02)
  Check "pip is always on top" (Topmost $h)
  $wa = New-Object W3+Rc; [void][W3]::SystemParametersInfo(0x30, 0, [ref]$wa, 0)
  Check "pip sits at the bottom right of the work area" (($wa.R - $r.R) -lt 40 * $s -and ($wa.B - $r.B) -lt 40 * $s -and $r.R -le $wa.R -and $r.B -le $wa.B)
  Move-Client $h 200 150; Start-Sleep -Milliseconds 100; Wiggle $h 200 150; Start-Sleep -Milliseconds 600
  Print-Window $h "$shots\20-pip.png"
  # drag to move
  $c = Get-Client $h
  Drag-Client $h 300 200 100 60; Start-Sleep -Milliseconds 400
  $m = Get-WinRect $h
  Check "pip moves with a drag on the video" (($r.L - $m.L) -gt 100 -and ($r.T - $m.T) -gt 60)
  Check "drag keeps the size" (($m.R - $m.L) -eq ($r.R - $r.L))
  # resize from the right edge
  $edgeX = ($m.R - $m.L) - 2; $midY = [int](($m.B - $m.T) / 2)
  Drag-Client $h $edgeX $midY ($edgeX + 120) $midY; Start-Sleep -Milliseconds 500
  $z = Get-WinRect $h
  "after resize $($z.R - $z.L)x$($z.B - $z.T)"
  Check "edge resize grows the pip" (($z.R - $z.L) -gt ($m.R - $m.L) + 60)
  Check "edge resize keeps the aspect" ([Math]::Abs((($z.R - $z.L) / ($z.B - $z.T)) - 4 / 3) -lt 0.02)
  Print-Window $h "$shots\21-pip-resized.png"
  # play/pause in the reduced bar: centre button
  Wiggle $h 200 150; Start-Sleep -Milliseconds 400
  $pc = Get-Client $h
  Click-Client $h ([int]($pc.W / 2)) ([int]($pc.H - 22 * $s - 8 * $s)); Start-Sleep -Milliseconds 500
  Print-Window $h "$shots\22-pip-paused.png"
  Click-Client $h ([int]($pc.W / 2)) ([int]($pc.H - 22 * $s - 8 * $s)); Start-Sleep -Milliseconds 400
  Press $ESC; Start-Sleep -Milliseconds 800
  $back = Get-WinRect $h
  Check "Esc restores the previous placement" ($back.L -eq $before.L -and $back.T -eq $before.T -and $back.R -eq $before.R -and $back.B -eq $before.B)
  Letter 'I'; Start-Sleep -Milliseconds 700
  Check "I enters pip again" (((Get-WinRect $h).R - (Get-WinRect $h).L) -lt 700)
  Letter 'I'; Start-Sleep -Milliseconds 700
  Check "I leaves pip" (((Get-WinRect $h).R - (Get-WinRect $h).L) -gt 1000)
  Menu $h @($DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $ENTER); Start-Sleep -Milliseconds 300   # topmost off again

  "--- settings panel"
  Press-With 0x11 0xBC; Start-Sleep -Milliseconds 800
  Print-Window $h "$shots\30-settings.png"
  Press 0x09; Press $DOWN; Press $RIGHT; Start-Sleep -Milliseconds 300
  Print-Window $h "$shots\31-settings-focus.png"
  Press $ESC; Start-Sleep -Milliseconds 600
  Print-Window $h "$shots\32-settings-esc.png"
  Press-With 0x11 0xBC; Start-Sleep -Milliseconds 600
  Click-Client $h 300 300; Start-Sleep -Milliseconds 600
  Print-Window $h "$shots\33-settings-outside-click.png"
  $toml = Get-Content "$prof\settings.toml" -Raw -ErrorAction SilentlyContinue
  Check "keyboard change persisted (subtitle mode)" ($toml -match 'subtitle_mode = "always"')
  # mouse: reopen from the menu and click the "10 s" segment
  Menu $h @($DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $DOWN, $ENTER); Start-Sleep -Milliseconds 700
  $cl = Get-Client $h
  Click-Client $h ($cl.W - [int](360 * $s) + [int](290 * $s)) ([int]($cl.H * 0.44)); Start-Sleep -Milliseconds 400
  Print-Window $h "$shots\34-settings-click.png"
  Press $ESC; Start-Sleep -Milliseconds 500
} finally { Stop-Lanterna $app }

# ------------------------------------------------------------------ load subtitles from disk
"--- load subtitles"
$srt = "$env:TEMP\lanterna-3b-test.srt"
@"
1
00:00:00,500 --> 00:00:19,000
SOTTOTITOLO ESTERNO DI PROVA

"@ | Set-Content $srt -Encoding UTF8
$prof = Fresh-Profile "b"
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "`"$Sample\h264-1080p.mp4`"")
$h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep -Milliseconds 2500
  Menu $h @($DOWN, $DOWN, $RIGHT, $DOWN)   # Sottotitoli > (no tracks) ... > Carica
  Start-Sleep -Milliseconds 300; Shot $h "$shots\40-menu-no-subs.png"
  Press $ENTER; Start-Sleep -Milliseconds 2000
  if (Foreground-Is-Ours) {
    [System.Windows.Forms.SendKeys]::SendWait($srt.Replace("(", "{(}").Replace(")", "{)}")); Start-Sleep -Milliseconds 300
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
  } else { Write-Host "WARN: dialog is not foreground, typing skipped" }
  Start-Sleep -Milliseconds 2000
  [void](Focus-Win $h); Start-Sleep -Milliseconds 600
  Shot $h "$shots\41-external-subtitle.png"
  RightClick-Client $h 700 500; Start-Sleep -Milliseconds 500; Press $DOWN; Press $DOWN; Press $RIGHT; Start-Sleep -Milliseconds 300
  Shot $h "$shots\42-menu-external-subs.png"; Press $ESC; Press $ESC
} finally { Stop-Lanterna $app }

# ------------------------------------------------------------------ single instance
"--- single instance"
$prof = Fresh-Profile "c"
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "`"$Sample\h264-1080p.mp4`"")
$h = $app.Hwnd
try {
  Start-Sleep -Milliseconds 2000
  $before = [NI]::Title($h)
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p2 = Start-Process $Exe -ArgumentList @("--profile-dir", $prof, "`"$Sample\multi-audio-subs.mkv`"") -PassThru
  [void]$p2.WaitForExit(5000)
  Check "second process exits quickly ($($sw.ElapsedMilliseconds) ms)" ($p2.HasExited -and $sw.ElapsedMilliseconds -lt 3000)
  Start-Sleep -Milliseconds 1500
  "title: '$before' -> '$([NI]::Title($h))'"
  Check "running window opened the second file" ([NI]::Title($h) -like "multi-audio-subs.mkv*")
  Check "still one window process" (@(Get-Process lanterna -ErrorAction SilentlyContinue | Where-Object { $_.Id -eq $app.Proc.Id }).Count -eq 1)
  $p3 = Start-Process $Exe -ArgumentList @("--profile-dir", $prof) -PassThru; [void]$p3.WaitForExit(5000)
  Check "launch without file just focuses" ($p3.HasExited -and [NI]::Title($h) -like "multi-audio-subs.mkv*")
  # a different profile is a different instance
  $prof2 = Fresh-Profile "c2"
  $other = Start-Lanterna $Exe @("--profile-dir", $prof2, "`"$Sample\h264-1080p.mp4`"")
  Check "another profile starts its own instance" ($other.Hwnd -ne [IntPtr]::Zero -and -not $other.Proc.HasExited)
  Stop-Lanterna $other
} finally { Stop-Lanterna $app }

# ------------------------------------------------------------------ media keys, now playing, taskbar buttons
"--- media transport controls"
$prof = Fresh-Profile "d"
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "`"$Sample\multi-audio-subs.mkv`"")
$h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep -Milliseconds 2500
  $d = Find-Session "multi-audio-subs.mkv"
  Check "session published with the file name" ($null -ne $d)
  if ($d) {
    "session: app=$($d.App) status=$($d.Status) play=$($d.Play) pause=$($d.Pause) next=$($d.Next) prev=$($d.Previous) end=$($d.End)"
    Check "status Playing" ($d.Status -eq "Playing")
    Check "pause enabled, play disabled while playing" ($d.Pause -and -not $d.Play)
    Check "next/previous enabled (siblings in the folder)" ($d.Next -and $d.Previous)
    Check "timeline end is the duration" ([Math]::Abs($d.End - 20) -lt 1)
    $others = @(Get-Sessions | ForEach-Object { Describe-Session $_ } | Where-Object { $_.Title -ne "multi-audio-subs.mkv" -and $_.Status -eq "Playing" })
    if ($others.Count -eq 0) {
      [NI]::KeyEvent(0xB3, $true); [NI]::KeyEvent(0xB3, $false); Start-Sleep -Milliseconds 800
      "media key: real VK_MEDIA_PLAY_PAUSE sent"
    } else {
      "media key: other sessions are playing ($($others.Count)); using TryTogglePlayPauseAsync on our own session instead"
      [void](Await ($d.Session.TryTogglePlayPauseAsync()) ([bool])); Start-Sleep -Milliseconds 800
    }
    $d = Find-Session "multi-audio-subs.mkv"
    Check "media key pauses (status Paused, play enabled)" ($d.Status -eq "Paused" -and $d.Play)
    # taskbar thumbnail button click (WM_COMMAND, THBN_CLICKED = 0x1800, id 2 = play/pause)
    [void][W3]::PostMessage([IntPtr]$h, 0x111, [IntPtr](0x1800 * 65536 + 2), [IntPtr]::Zero); Start-Sleep -Milliseconds 800
    $d = Find-Session "multi-audio-subs.mkv"
    Check "taskbar play/pause button resumes" ($d.Status -eq "Playing")
    [void](Await ($d.Session.TrySkipNextAsync()) ([bool])); Start-Sleep -Milliseconds 1500
    "after next: title '$([NI]::Title($h))'"
    Check "next from the system controls opens another file" ([NI]::Title($h) -notlike "multi-audio-subs.mkv*")
  }
  $log = Get-ChildItem $prof -Filter "*.log" -Recurse -ErrorAction SilentlyContinue | Get-Content -Raw -ErrorAction SilentlyContinue
  Check "no integration warnings in the log" (-not ($log -match "unavailable"))
} finally { Stop-Lanterna $app }

# ------------------------------------------------------------------ error OSD duration
"--- error OSD"
$prof = Fresh-Profile "e"
$bad = "$env:TEMP\lanterna-3b-not-a-video.mp4"; Set-Content $bad "this is not a video" 
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "`"$bad`"")
$h = $app.Hwnd
try {
  [void](Focus-Win $h)
  $t = [Diagnostics.Stopwatch]::StartNew(); $shown = $false; $first = $null; $gone = $null
  $c = Get-Client $h; $s = [NI]::GetDpiForWindow([IntPtr]$h) / 96.0
  $x = [int]($c.W / 2 - 200 * $s); $y = [int](20 * $s)
  while ($t.ElapsedMilliseconds -lt 9000) {
    $n = White-Count $h $x $y ([int](400 * $s)) ([int](70 * $s))
    if (-not $shown -and $n -gt 40) { $shown = $true; $first = $t.ElapsedMilliseconds; Print-Window $h "$shots\50-error-osd.png" }
    if ($shown -and $n -lt 10) { $gone = $t.ElapsedMilliseconds; break }
    Start-Sleep -Milliseconds 100
  }
  $held = if ($first -and $gone) { $gone - $first } else { -1 }
  "error OSD first seen at $first ms, gone at $gone ms (held ~$held ms)"
  Check "error OSD is visible for about 4 s" ($held -ge 3300 -and $held -le 5200)
} finally { Stop-Lanterna $app }
"fails: $script:Fails"
