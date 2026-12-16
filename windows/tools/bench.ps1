# Startup timing table: runs --measure N times per exe/sample and prints first-run and median (runs 2..N) of first_frame_ms.
param([int]$Runs = 6)
$root = "C:\WebDev\lanterna"
$exes = [ordered]@{
  "prototype" = @{ Exe = "$root\prototypes\win32-rs\target\release\lanterna-win32.exe"; Args = @(); Log = "$root\prototypes\win32-rs\target\release\timings.log" }
  "lanterna"  = @{ Exe = "$root\target\release\lanterna.exe"; Args = @("--profile-dir", "$env:TEMP\lanterna-bench-profile"); Log = "$root\target\release\timings.log" }
}
$samples = "h264-1080p.mp4", "hevc10-hdr10-2160p.mp4"
"{0,-10} {1,-24} {2,8} {3,8} {4,8} {5,8}   {6}" -f "impl", "sample", "window", "loaded", "first", "median", "all first_frame_ms"
foreach ($s in $samples) {
  foreach ($name in $exes.Keys) {
    $e = $exes[$name]; $ff = @(); $ld = @(); $wn = @()
    foreach ($i in 1..$Runs) {
      $p = Start-Process $e.Exe -ArgumentList (@($e.Args) + @("`"$root\samples\$s`"", "--measure")) -PassThru
      [void]$p.WaitForExit(30000); if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
      $line = @(Get-Content $e.Log)[-1]
      if ($line -match '"window_ms":(-?\d+),"loaded_ms":(-?\d+),"first_frame_ms":(-?\d+)') { $wn += [int]$Matches[1]; $ld += [int]$Matches[2]; $ff += [int]$Matches[3] }
      Start-Sleep -Milliseconds 500
    }
    $rest = $ff[1..($ff.Count - 1)] | Sort-Object; $med = $rest[[int][Math]::Floor($rest.Count / 2)]
    $mw = ($wn[1..($wn.Count - 1)] | Sort-Object)[[int][Math]::Floor($rest.Count / 2)]
    $ml = ($ld[1..($ld.Count - 1)] | Sort-Object)[[int][Math]::Floor($rest.Count / 2)]
    "{0,-10} {1,-24} {2,8} {3,8} {4,8} {5,8}   [{6}]" -f $name, $s, $mw, $ml, $ff[0], $med, ($ff -join ",")
  }
}
