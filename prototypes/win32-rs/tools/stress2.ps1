param([string]$Exe, [string]$File, [int]$Rounds = 25, [int]$Seed = 3)
. "$PSScriptRoot\Input.ps1"
$log = Join-Path (Split-Path $Exe) "debug.log"
function Cnt($pat) { if (Test-Path $log) { @(Select-String -Path $log -Pattern $pat).Count } else { 0 } }
Remove-Item $log -ErrorAction SilentlyContinue
$p = Start-Process $Exe -ArgumentList "`"$File`"" -PassThru
$rnd = New-Object System.Random $Seed
$fails = 0
try {
  Start-Sleep 3; $p.Refresh(); $h = $p.MainWindowHandle; Focus-Win $h
  Press 0x20
  $r = Get-WinRect $h; $cx = $r.L + 600; $cy = $r.T + 500; Move-Mouse $cx $cy
  foreach ($i in 1..$Rounds) {
    Focus-Win $h; $k = $rnd.Next(0,3)
    if ($k -eq 0) { Press 0x27; Press 0x27; 1..5 | % { Press 0x28 } } elseif ($k -eq 1) { Press 0x25; Press 0x28 }
    Start-Sleep -Milliseconds (1800 + $rnd.Next(0,1800))
    $hid = (Cnt "opacity 0") -gt (Cnt "opacity 1") -or $true
    $m0 = Cnt "DBG mousemove"; $o0 = Cnt "opacity 1"; $z0 = Cnt "opacity 0"
    $dx = $rnd.Next(20,200) * ($rnd.Next(0,2)*2-1); $dy = $rnd.Next(20,200) * ($rnd.Next(0,2)*2-1)
    $cx = [Math]::Max($r.L+100,[Math]::Min($r.R-100,$cx+$dx)); $cy = [Math]::Max($r.T+100,[Math]::Min($r.B-200,$cy+$dy))
    Move-Mouse $cx $cy
    Start-Sleep -Milliseconds 700
    $m1 = Cnt "DBG mousemove"; $o1 = Cnt "opacity 1"
    $wasHidden = ($z0 -ge ($o0))   # zero events >= one events => bar was hidden before the move
    "round $i key=$k moves+=$($m1-$m0) opacity1+=$($o1-$o0) wasHidden=$wasHidden cursorVisible=$([NI]::CursorVisible())"
    if ($wasHidden -and ($o1 -eq $o0)) { $fails++; Shot $h "$PSScriptRoot\..\screenshots\t\FAIL$i.png"; "  ^^^ FAIL"
      $p.Refresh(); "  responding=$($p.Responding) exited=$($p.HasExited) threads=$($p.Threads.Count)"
      $p.Threads | % { "  tid $($_.Id) state=$($_.ThreadState) wait=$($_.WaitReason)" }
      break }
  }
} finally { if ($p.HasExited) { "PLAYER EXITED code=$($p.ExitCode)" } else { Stop-Process -Id $p.Id -Force } }
"fails=$fails"
