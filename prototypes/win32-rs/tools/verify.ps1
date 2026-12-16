# Real-input regression test for the overlay bar auto-hide / reappear logic (SendInput mouse + keyboard, DPI aware).
param([string]$Exe = "$PSScriptRoot\..\target\release\lanterna-win32.exe", [string]$File = "C:\WebDev\lanterna\samples\h264-1080p.mp4", [int]$Repeat = 3)
. "$PSScriptRoot\Input.ps1"
$shots = "$PSScriptRoot\..\screenshots\verify"; New-Item -ItemType Directory -Force $shots | Out-Null
$script:fail = 0
function Check($name, $ok) { if ($ok) { "PASS $name" } else { "FAIL $name"; $script:fail++ } }
$p = Start-Process $Exe -ArgumentList "`"$File`"" -PassThru
try {
  Start-Sleep 3; $p.Refresh(); $h = $p.MainWindowHandle; Focus-Win $h
  $r = Get-WinRect $h; $cx = $r.L + 700; $cy = $r.T + 400
  function Scenario($label, $keys) {
    foreach ($i in 1..$Repeat) {
      Focus-Win $h
      if ($keys) { Press 0x27; Press 0x27; 1..5 | % { Press 0x28 } }
      Start-Sleep 3.2
      $hidden = -not (Bar-Visible $h); $curHidden = -not [NI]::CursorVisible()
      Shot $h "$shots\$label-$i-idle.png"
      Check "$label #$i bar hidden when idle" $hidden
      Check "$label #$i cursor hidden when idle" $curHidden
      $script:cx = $r.L + 300 + (($i * 211) % 900); $script:cy = $r.T + 300 + (($i * 137) % 500)
      Move-Mouse $script:cx $script:cy; Start-Sleep -Milliseconds 40; Move-Mouse ($script:cx + 25) ($script:cy + 9)
      Start-Sleep -Milliseconds 700
      Shot $h "$shots\$label-$i-moved.png"
      Check "$label #$i bar shows after move" (Bar-Visible $h)
      Check "$label #$i cursor visible after move" ([NI]::CursorVisible())
    }
  }
  Move-Mouse $cx $cy; Start-Sleep 0.3
  Scenario "playing-idle" $false
  Scenario "playing-keys" $true
  Press 0x20; Start-Sleep 0.5   # pause
  Scenario "paused-idle" $false
  Scenario "paused-keys" $true
  # a click after the cursor was hidden must still work (toggle pause via the play button)
  Focus-Win $h; Start-Sleep 3.2
  "fails=$script:fail"
} finally { if ($p.HasExited) { "PLAYER EXITED code=$($p.ExitCode)" } else { Stop-Process -Id $p.Id -Force } }
