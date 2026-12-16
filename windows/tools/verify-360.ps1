# 360 video interaction check with real input (SendInput) and UI Automation: drag, inertia, zoom, keys, compass, menu, click, flat video, smoothness.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples",
      [string]$Shots = "$PSScriptRoot\screenshots\360")
. "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$UIA = [System.Windows.Automation.AutomationElement]; $Scope = [System.Windows.Automation.TreeScope]
function Child($root, [string]$id) { $root.FindFirst($Scope::Descendants, (New-Object System.Windows.Automation.PropertyCondition ($UIA::AutomationIdProperty), $id)) }
function Compass($root) { Child $root "Compass" }
function Heading($root) {
  $c = Compass $root; if (-not $c) { return $null }
  $v = $c.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
  if ($v -match '(\d+)') { [int]$Matches[1] } else { $null }
}
function Fov($root) {
  $c = Compass $root; if (-not $c) { return $null }
  if ($c.Current.HelpText -match 'campo visivo (\d+)') { [int]$Matches[1] } else { $null }
}
function Diff360($a, $b) { $d = ($b - $a) % 360; if ($d -gt 180) { $d -= 360 }; if ($d -lt -180) { $d += 360 }; $d }
function Start-Sample([string]$file, [string]$profileName) {
  $profile = "$env:TEMP\$profileName"; Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
  $script:Profile = $profile
  $a = Start-Lanterna $Exe @("--profile-dir", $profile, "--verbose", "--mpv-opt", "loop-file=inf", "`"$Sample\$file`"")
  if ($a.Hwnd -ne [IntPtr]::Zero) { [void](Focus-Win $a.Hwnd); Start-Sleep -Milliseconds 2500 }
  $a
}
$script:KeyHwnd = [IntPtr]::Zero
function Press($vk) { if (-not (Foreground-Is-Ours)) { [void](Focus-Win $script:KeyHwnd) }; [NI]::KeyEvent([uint16]$vk, $true); [NI]::KeyEvent([uint16]$vk, $false); Start-Sleep -Milliseconds 90 }
function Press-With($mod, $vk) {
  if (-not (Foreground-Is-Ours)) { [void](Focus-Win $script:KeyHwnd) }
  [NI]::KeyEvent([uint16]$mod, $true); Start-Sleep -Milliseconds 30
  [NI]::KeyEvent([uint16]$vk, $true); [NI]::KeyEvent([uint16]$vk, $false); Start-Sleep -Milliseconds 30
  [NI]::KeyEvent([uint16]$mod, $false); Start-Sleep -Milliseconds 90
}
function Clear-Ctrl { [NI]::KeyEvent(0x11, $false) }
function Ctrl-Wheel($d) { if (-not (Foreground-Is-Ours)) { [void](Focus-Win $script:KeyHwnd) }; [NI]::KeyEvent(0x11, $true); Start-Sleep -Milliseconds 40; Wheel $d; Start-Sleep -Milliseconds 40; [NI]::KeyEvent(0x11, $false); Start-Sleep -Milliseconds 150 }
function Show-Controls($h) { Wiggle $h 500 400; Start-Sleep -Milliseconds 400 }
function Compass-Center($h) { $c = Get-Client $h; $s = [NI]::GetDpiForWindow([IntPtr]$h) / 96.0; @([int]($c.W - 44 * $s), [int](44 * $s)) }
function Counters([string]$when) {
  $line = @(Get-Content "$script:Profile\lanterna.log" -ErrorAction SilentlyContinue | Where-Object { $_ -match "frame counters \($when\)" })[-1]
  if ($line -match 'vo-dropped=(\S+) decoder-dropped=(\S+) delayed=(\S+)') { [pscustomobject]@{ Vo = $Matches[1]; Dec = $Matches[2]; Delayed = $Matches[3] } }
}
# Drives the native context menu with the keyboard: Down to "Video a 360" (the fifth entry), Right opens its submenu, Down picks the choice (1 Automatico .. 4 Disattivato), Enter.
function Open-Menu360($h, [int]$choice, [int]$entry = 5) {
  RightClick-Client $h 600 500; Start-Sleep -Milliseconds 500
  foreach ($i in 1..$entry) { Press 0x28 }
  Press 0x27
  if ($choice -gt 1) { foreach ($i in 2..$choice) { Press 0x28 } }
  Press 0x0D; Start-Sleep -Milliseconds 700
  $true
}

New-Item -ItemType Directory -Force $Shots | Out-Null
$deg = [char]0xB0

# ---------------------------------------------------------------- 360 video with metadata, 4K
$app = Start-Sample "360-equirect-mono.mp4" "lanterna-360-profile"; $h = $app.Hwnd; $script:KeyHwnd = $h
try {
  if ($h -eq [IntPtr]::Zero) { Check "window appears" $false; return }
  $root = $UIA::FromHandle($h); $c = Get-Client $h
  $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.ElapsedMilliseconds -lt 8000 -and -not (Child $root "Seek")) { Start-Sleep -Milliseconds 100 }
  Show-Controls $h
  Check "compass exposed for 360 video" ($null -ne (Compass $root))
  $cp = Compass $root
  Check "compass is a button named 'Ripristina vista'" ($cp.Current.Name -eq "Ripristina vista" -and $cp.Current.ControlType.ProgrammaticName -eq "ControlType.Button")
  Check "compass value is 'Direzione 0$deg'" ($cp.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -eq "Direzione 0$deg")
  Check "initial heading 0 and field of view 90" ((Heading $root) -eq 0 -and (Fov $root) -eq 90)
  Shot $h "$Shots\1-initial.png"

  # drag left by a quarter of the width: the view turns right by about FOV/4 (22.5)
  $y = [int]($c.H / 2); $x0 = [int]($c.W * 0.625); $x1 = [int]($c.W * 0.375)
  Drag-Client $h $x0 $y $x1 $y 12; Start-Sleep -Milliseconds 400
  $hd = Heading $root; Check "drag left by 1/4 width turns the view right by ~22 degrees (got $hd)" ($hd -ge 20 -and $hd -le 25)
  Shot $h "$Shots\2-dragged-quarter.png"
  Drag-Client $h $x1 $y $x0 $y 12; Start-Sleep -Milliseconds 400
  $hd = Heading $root; Check "drag right brings it back (got $hd)" ($hd -le 2 -or $hd -ge 358)

  # flick: release while moving, then the view keeps turning for a moment and stops
  Move-Client $h $x0 $y; Start-Sleep -Milliseconds 80; [NI]::Button($true); Start-Sleep -Milliseconds 60
  foreach ($i in 1..10) { Move-Client $h ($x0 - 40 * $i) $y; Start-Sleep -Milliseconds 16 }
  [NI]::Button($false); Start-Sleep -Milliseconds 30
  $atRelease = Heading $root; Start-Sleep -Milliseconds 1800
  $later = Heading $root; Start-Sleep -Milliseconds 400; $later2 = Heading $root
  Check "inertia continues after release (release $atRelease, later $later)" ((Diff360 $atRelease $later) -ge 5)
  Check "inertia stops (heading stable: $later / $later2)" ($later -eq $later2)
  Shot $h "$Shots\3-after-inertia.png"
  # a new drag cancels inertia
  Move-Client $h $x0 $y; Start-Sleep -Milliseconds 80; [NI]::Button($true); Start-Sleep -Milliseconds 60
  foreach ($i in 1..10) { Move-Client $h ($x0 - 40 * $i) $y; Start-Sleep -Milliseconds 16 }
  [NI]::Button($false); Start-Sleep -Milliseconds 20
  Press 0x41; $a1 = Heading $root; Start-Sleep -Milliseconds 400; $a2 = Heading $root
  Check "a key press cancels inertia ($a1 -> $a2)" ((Diff360 $a1 $a2) -le 1)
  Press 0x52; Start-Sleep -Milliseconds 600

  # zoom
  Ctrl-Wheel 120; $f1 = Fov $root; Check "Ctrl+wheel up zooms in (fov $f1)" ($f1 -ge 80 -and $f1 -le 83)
  Shot $h "$Shots\4-zoom-osd.png"
  Ctrl-Wheel -120; Ctrl-Wheel -120; $f2 = Fov $root; Check "Ctrl+wheel down zooms out (fov $f2)" ($f2 -gt $f1)
  Press-With 0x11 0xBB; $f3 = Fov $root; Check "Ctrl+Plus zooms in (fov $f3)" ($f3 -lt $f2)
  Press-With 0x11 0xBD; Press-With 0x11 0xBD; $f4 = Fov $root; Check "Ctrl+Minus zooms out (fov $f4)" ($f4 -gt $f3)
  $vol0 = $null
  # keys
  Press 0x52; Start-Sleep -Milliseconds 600
  Check "R resets heading and field of view" ((Heading $root) -eq 0 -and (Fov $root) -eq 90)
  Press-With 0x11 0x27; Check "Ctrl+Right turns 15 degrees right" ((Heading $root) -eq 15)
  Press-With 0x11 0x27; Press-With 0x11 0x25; Press-With 0x11 0x25; Press-With 0x11 0x25
  Check "Ctrl+Left turns left (heading $(Heading $root))" ((Heading $root) -eq 345)
  Press-With 0x11 0x26; Press-With 0x11 0x28; Check "Ctrl+Up/Down leave the heading alone" ((Heading $root) -eq 345)
  Press 0x52; Start-Sleep -Milliseconds 600

  # compass click resets (animated)
  Press-With 0x11 0x27; Press-With 0x11 0x27; Press-With 0x11 0x27; Show-Controls $h
  Check "heading is 45 before the compass click" ((Heading $root) -eq 45)
  Shot $h "$Shots\5-compass-45.png"
  $cc = Compass-Center $h; Click-Client $h $cc[0] $cc[1]; Start-Sleep -Milliseconds 120
  $mid = Heading $root; Start-Sleep -Milliseconds 500
  Check "compass click resets the view (animated: mid $mid, end $(Heading $root))" ((Heading $root) -eq 0 -and $mid -gt 0 -and $mid -lt 45)
  Check "the compass click did not pause" ((Child $root "PlayPause").Current.Name -eq "Pausa")

  # plain click pauses, drag does not
  Click-Client $h 600 500; Start-Sleep -Milliseconds 900
  Check "plain click still pauses" ((Child $root "PlayPause").Current.Name -eq "Riproduci")
  Click-Client $h 600 500; Start-Sleep -Milliseconds 900
  Check "plain click resumes" ((Child $root "PlayPause").Current.Name -eq "Pausa")
  Check "the click did not move the view" ((Heading $root) -eq 0)

  # smoothness: 3 seconds of continuous dragging on the 4K sample
  Show-Controls $h; $before = $null
  Move-Client $h $x0 $y; Start-Sleep -Milliseconds 200; [NI]::Button($true); Start-Sleep -Milliseconds 100
  $sw = [Diagnostics.Stopwatch]::StartNew(); $n = 0
  while ($sw.ElapsedMilliseconds -lt 3000) { $t = $sw.ElapsedMilliseconds / 1000.0; Move-Client $h ($c.W / 2 + 0.3 * $c.W * [Math]::Sin($t * 3.0)) ($y + 0.15 * $c.H * [Math]::Sin($t * 2.0)); $n++; Start-Sleep -Milliseconds 8 }
  Move-Client $h ($c.W / 2) $y; Start-Sleep -Milliseconds 150; [NI]::Button($false); Start-Sleep -Milliseconds 800
  $s = Counters "drag start"; $e = Counters "drag end"
  "INFO drag moves sent: $n; counters at start: $($s | Out-String -Width 200)"
  "INFO counters at end: $($e | Out-String -Width 200)"
  if ($s -and $e) { Check "frame counters read (dropped during drag: vo $([int]$e.Vo - [int]$s.Vo), decoder $([int]$e.Dec - [int]$s.Dec), delayed $([int]$e.Delayed - [int]$s.Delayed))" $true } else { Check "frame counters read" $false }
  Press 0x52; Start-Sleep -Milliseconds 600

  # idle CPU after the inertia stopped (paused video, nothing should tick)
  Click-Client $h 600 500; Start-Sleep -Milliseconds 900
  Move-Client $h 50 50; Start-Sleep -Milliseconds 3500
  $p = Get-Process -Id $app.Proc.Id; $c0 = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep -Milliseconds 5000; $p.Refresh(); $c1 = $p.TotalProcessorTime.TotalMilliseconds
  "INFO idle CPU while paused after inertia: $([Math]::Round($c1 - $c0, 1)) ms over 5 s"
  Check "idle CPU is negligible (< 100 ms in 5 s)" (($c1 - $c0) -lt 100)
} finally { Clear-Ctrl; Stop-Lanterna $app }

# ---------------------------------------------------------------- no metadata: menu toggles 360
$app = Start-Sample "360-equirect-nometa.mp4" "lanterna-360-profile2"; $h = $app.Hwnd; $script:KeyHwnd = $h
try {
  $root = $UIA::FromHandle($h); Show-Controls $h
  Check "no compass without metadata" ($null -eq (Compass $root))
  Shot $h "$Shots\6-nometa-flat.png"
  $ok = Open-Menu360 $h 2; Show-Controls $h
  Check "menu 'Attivo' turns 360 on (compass appears)" ($ok -and $null -ne (Compass $root))
  Shot $h "$Shots\7-menu-on.png"
  $c = Get-Client $h
  Drag-Client $h ([int]($c.W * 0.625)) ([int]($c.H / 2)) ([int]($c.W * 0.375)) ([int]($c.H / 2)) 12; Start-Sleep -Milliseconds 400
  Check "drag works after enabling (heading $(Heading $root))" ((Heading $root) -ge 20)
  $ok = Open-Menu360 $h 4; Show-Controls $h
  Check "menu 'Disattivato' turns it off again" ($ok -and $null -eq (Compass $root))
  $ok = Open-Menu360 $h 1; Show-Controls $h
  Check "menu 'Automatico' follows the file (flat here)" ($ok -and $null -eq (Compass $root))
} finally { Clear-Ctrl; Stop-Lanterna $app }

# ---------------------------------------------------------------- flat video
$app = Start-Sample "h264-1080p.mp4" "lanterna-360-profile3"; $h = $app.Hwnd; $script:KeyHwnd = $h
try {
  $root = $UIA::FromHandle($h); Show-Controls $h
  Check "flat video: no compass" ($null -eq (Compass $root))
  Press 0x52; Press-With 0x11 0x27; Ctrl-Wheel 120; Start-Sleep -Milliseconds 300
  Check "flat video: R, Ctrl+Right, Ctrl+wheel do nothing (still no compass, still playing)" ($null -eq (Compass $root) -and (Child $root "PlayPause").Current.Name -eq "Pausa")
  Shot $h "$Shots\8-flat.png"
} finally { Clear-Ctrl; Stop-Lanterna $app }
"fails: $script:Fails"
