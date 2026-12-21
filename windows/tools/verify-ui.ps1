# Real-input verification of the player UI: controls, auto-hide, seek, volume, keyboard, fullscreen, resize.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples")
. "$PSScriptRoot\Input.ps1"
$shots = "$PSScriptRoot\screenshots\ui"; $profile = "$env:TEMP\lanterna-verify-profile"
Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
$app = Start-Lanterna $Exe @("--profile-dir", $profile, "`"$Sample\multi-audio-subs.mkv`"")
$h = $app.Hwnd
try {
  if ($h -eq [IntPtr]::Zero) { Check "window appears" $false; return }
  [void](Focus-Win $h); Start-Sleep 2.5
  $c = Get-Client $h; $g = Bar-Geom $h
  "client $($c.W)x$($c.H) scale $($g.S)"
  Move-Client $h 200 200; Start-Sleep -Milliseconds 100; Move-Client $h 230 215; Start-Sleep 0.8
  $vis = $false; foreach ($i in 1..5) { if (Bar-Visible $h) { $vis = $true; break }; Start-Sleep -Milliseconds 300 }
  Check "controls visible after mouse move" $vis
  Shot $h "$shots\01-controls.png"
  Start-Sleep 3.0
  Check "controls hidden after 2 s idle (playing)" (-not (Bar-Visible $h))
  Check "cursor hidden with the controls" (-not [NI]::CursorVisible())
  Shot $h "$shots\02-idle.png"
  Move-Client $h 260 240; Start-Sleep 0.7
  Check "controls reappear on move" (Bar-Visible $h)
  Check "cursor back on move" ([NI]::CursorVisible())

  # hover the seek slider: tooltip + thumbnail
  Move-Client $h $g.SeekX0 $g.SeekCy; Start-Sleep -Milliseconds 100
  Move-Client $h ($g.SeekX0 + ($g.SeekX1 - $g.SeekX0) * 0.6) $g.SeekCy; Start-Sleep 1.8
  Shot-Bar $h "$shots\03-hover-seek.png"
  Check "controls stay while pointer is over them" (Bar-Visible $h)
  Start-Sleep 2.5
  Check "controls still visible after 2 s hovering the bar" (Bar-Visible $h)

  # click to seek at 25 %, then drag to 75 %
  Click-Client $h ($g.SeekX0 + ($g.SeekX1 - $g.SeekX0) * 0.25) $g.SeekCy; Start-Sleep 0.8
  Shot-Bar $h "$shots\04-click-seek-25.png"
  Drag-Client $h ($g.SeekX0 + ($g.SeekX1 - $g.SeekX0) * 0.25) $g.SeekCy ($g.SeekX0 + ($g.SeekX1 - $g.SeekX0) * 0.75) $g.SeekCy
  Start-Sleep 0.8; Shot-Bar $h "$shots\05-drag-seek-75.png"

  # volume: hover speaker to expand slider, fetch live slider bounds after expansion, click (30 %), wheel, keys
  $gMute = Bar-Geom $h
  Move-Client $h $gMute.Mute $gMute.Cy; Start-Sleep -Milliseconds 350
  $gVol = Bar-Geom $h
  Click-Client $h ($gVol.VolX0 + ($gVol.VolX1 - $gVol.VolX0) * 0.3) $gVol.Cy; Start-Sleep 0.5
  Shot-Bar $h "$shots\06-volume-30.png"
  Move-Client $h 600 400; Wheel 120; Wheel 120; Start-Sleep 0.4; Shot-Bar $h "$shots\07-wheel-up.png"
  Press 0x28; Press 0x28; Start-Sleep 0.4; Shot-Bar $h "$shots\08-keys-down.png"
  Letter "m"; Start-Sleep 0.4; Shot-Bar $h "$shots\09-mute.png"; Letter "m"

  # pause shows controls and keeps them; glyph pops
  Press 0x20; Start-Sleep 0.12; Shot $h "$shots\10-pause-glyph.png"; Start-Sleep 3.5
  Check "controls never hide while paused" (Bar-Visible $h)
  Shot-Bar $h "$shots\11-paused.png"
  Press 0x20; Start-Sleep 0.3

  # keyboard table: OSD captures
  foreach ($k in @(@("right", 0x27), @("left", 0x25), @("j", 74), @("l", 76))) { Press $k[1]; Start-Sleep 0.25; Shot-Crop $h ([int]($c.W/2 - 300)) 0 600 160 "$shots\12-key-$($k[0]).png" }
  Press 0xDD; Press 0xDD; Start-Sleep 0.2   # ] on US layouts (WM_CHAR)
  Letter "s"; Start-Sleep 0.3; Shot-Crop $h ([int]($c.W/2 - 300)) 0 600 160 "$shots\13-subs.png"
  Letter "a"; Start-Sleep 0.3; Shot-Crop $h ([int]($c.W/2 - 300)) 0 600 160 "$shots\14-audio.png"
  Press 0x08; Start-Sleep 0.2

  # fullscreen in/out
  $before = Get-WinRect $h
  Letter "f"; Start-Sleep 1.0
  $r = Get-WinRect $h; $sw = [NI]::GetSystemMetrics(0)
  Check "F enters fullscreen (window covers the screen)" ((($r.R - $r.L) -ge $sw) -and $r.L -le 0)
  Shot $h "$shots\15-fullscreen.png"
  Press 0x1B; Start-Sleep 1.0
  $after = Get-WinRect $h
  Check "Esc restores the previous window rect" (($after.L -eq $before.L) -and ($after.R -eq $before.R) -and ($after.T -eq $before.T))
  Press 0x0D; Start-Sleep 0.8; Press 0x0D; Start-Sleep 0.8   # Enter toggles twice
  # double click toggles fullscreen
  Move-Client $h 500 300; Start-Sleep 0.2; Click-Client $h 500 300; Click-Client $h 500 300; Start-Sleep 1.0
  $r = Get-WinRect $h; Check "double click enters fullscreen" (($r.R - $r.L) -ge $sw)
  Press 0x1B; Start-Sleep 0.8

  # drag the window by the video area
  $r0 = Get-WinRect $h; $c = Get-Client $h
  Drag-Client $h 400 300 700 450 20; Start-Sleep 0.5
  $r1 = Get-WinRect $h
  Check "dragging the video moves the window" (($r1.L -ne $r0.L) -or ($r1.T -ne $r0.T))
  # resize
  [NI]::SetWindowPos([IntPtr]$h, [IntPtr]::Zero, 200, 200, 1200, 700, 0x4) | Out-Null; Start-Sleep 0.8
  Wiggle $h 300 300; Start-Sleep 0.6; $r2 = Get-WinRect $h; $c2 = Get-Client $h; "after resize: window $($r2.L),$($r2.T) $($r2.R-$r2.L)x$($r2.B-$r2.T) client $($c2.W)x$($c2.H)"; Shot-Window $h "$shots\16-resized.png"
  Check "controls visible after resize" (Bar-Visible $h)
  Letter "q"; [void]$app.Proc.WaitForExit(6000)
  Check "Q quits cleanly" $app.Proc.HasExited
  if (Test-Path "$profile\settings.toml") { "--- settings.toml"; Get-Content "$profile\settings.toml" | Select-Object -Last 8 }
} finally { Stop-Lanterna $app }
"fails=$script:Fails"
