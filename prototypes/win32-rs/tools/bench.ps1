# usage: bench.ps1 -File x.mp4 -Label name [-Opts "k=v","k2=v2"] [-Runs 6]; prints first_frame_ms and loaded_ms per run + median of runs 2..N
param([string]$File, [string]$Label, [string[]]$Opts = @(), [int]$Runs = 6)
$exe = "$PSScriptRoot\..\target\release\lanterna-win32.exe"
$tl = "$PSScriptRoot\..\target\release\timings.log"
$args2 = @("`"$File`"", "--measure"); foreach ($o in $Opts) { $args2 += "--mpv-opt"; $args2 += "`"$o`"" }
$ff = @(); $ld = @()
foreach ($i in 1..$Runs) {
  $n0 = if (Test-Path $tl) { @(Get-Content $tl).Count } else { 0 }
  $p = Start-Process $exe -ArgumentList $args2 -PassThru
  [void]$p.WaitForExit(30000); if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
  $line = @(Get-Content $tl)[-1]
  if ($line -match '"loaded_ms":(-?\d+),"first_frame_ms":(-?\d+)') { $ld += [int]$Matches[1]; $ff += [int]$Matches[2] }
  Start-Sleep -Milliseconds 500
}
$rest = $ff[1..($ff.Count-1)] | Sort-Object; $med = $rest[[int][Math]::Floor($rest.Count/2)]
"{0,-28} {1,-8} first={2,4} median(2..N)={3,4}  all=[{4}] loaded=[{5}]" -f $Label, (Split-Path $File -Leaf).Substring(0,[Math]::Min(8,(Split-Path $File -Leaf).Length)), $ff[0], $med, ($ff -join ','), ($ld -join ',')
