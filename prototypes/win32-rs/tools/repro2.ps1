param([string]$Exe, [string]$File, [int]$Rounds = 6)
. "$PSScriptRoot\Input.ps1"
$p = Start-Process $Exe -ArgumentList "`"$File`"" -PassThru
try {
  Start-Sleep 3
  $h = $p.MainWindowHandle; Focus-Win $h
  Wiggle $h; Start-Sleep 3; Press 0x20; Start-Sleep 3
  foreach ($i in 1..$Rounds) {
    Press 0x27; Press 0x27; 1..5 | % { Press 0x28 }
    Start-Sleep 3.2
    $r = Get-WinRect $h
    $dx = 200 + ($i * 150) % 1400; $dy = 300 + ($i * 97) % 700; Focus-Win $h
    Wiggle $h $dx $dy
    "round $i under=$([NI]::UnderCursor()) cursorVisible=$([NI]::CursorVisible())"
    Start-Sleep 0.5; Shot $h "$PSScriptRoot\..\screenshots\t\r$i.png"
  }
} finally { Stop-Process -Id $p.Id -Force }
