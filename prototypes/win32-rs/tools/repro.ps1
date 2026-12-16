param([string]$Exe, [string]$File, [string]$Out = "$PSScriptRoot\..\screenshots\t")
. "$PSScriptRoot\Input.ps1"
New-Item -ItemType Directory -Force $Out | Out-Null
$p = Start-Process $Exe -ArgumentList "`"$File`"" -PassThru
try {
  Start-Sleep 3
  $h = $p.MainWindowHandle
  Focus-Win $h
  $r = Get-WinRect $h; "rect $($r.L),$($r.T),$($r.R),$($r.B)"
  Wiggle $h; Start-Sleep -Milliseconds 400; Shot $h "$Out\a_shown.png"
  Start-Sleep 3; Shot $h "$Out\b_hidden.png"; "cursor visible while idle: $([NI]::CursorVisible())"
  Press 0x20  # space -> pause
  Start-Sleep 3
  Press 0x27; Press 0x27; 1..5 | % { Press 0x28 }
  Start-Sleep 3.5; Shot $h "$Out\c_hidden_after_keys.png"
  foreach ($i in 1..3) { Wiggle $h (100+$i*20) (120+$i*10); Start-Sleep -Milliseconds 500; Shot $h "$Out\d_move$i.png"; Start-Sleep 3 }
} finally { Stop-Process -Id $p.Id -Force }
