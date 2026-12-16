param([string]$Exe, [string]$File, [int]$Rounds = 12, [switch]$Playing)
. "$PSScriptRoot\Input.ps1"
$p = Start-Process $Exe -ArgumentList "`"$File`"" -PassThru
$rnd = New-Object System.Random 7
try {
  Start-Sleep 3; $p.Refresh(); $h = $p.MainWindowHandle; Focus-Win $h
  if (-not $Playing) { Press 0x20 }
  foreach ($i in 1..$Rounds) {
    $kind = $rnd.Next(0,3)
    if ($kind -eq 0) { Press 0x27; Press 0x27; 1..5 | % { Press 0x28 } }
    elseif ($kind -eq 1) { Press 0x20; Press 0x25; 1..3 | % { Press 0x28 }; Press 0x20 }
    Start-Sleep -Milliseconds (2400 + $rnd.Next(0,1500))
    Wiggle $h (50 + $rnd.Next(0,1700)) (50 + $rnd.Next(0,900))
    "round $i kind=$kind"
    Start-Sleep -Milliseconds 600
    Shot $h "$PSScriptRoot\..\screenshots\t\s$i.png"
  }
} finally { Stop-Process -Id $p.Id -Force }
