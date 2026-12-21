# Check 2: UI at several DPI scales (--dpi flag) with PrintWindow captures of the player's own window only.
param(
  [string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe",
  [int[]]$Dpis = @(96, 120, 144, 192),
  [string]$Sample = "$PSScriptRoot\..\..\samples\series\Some Show - S01E01 - Pilot.mkv"
)
. "$PSScriptRoot\Input.ps1"
$out = "$PSScriptRoot\screenshots\checks"; New-Item -ItemType Directory -Force $out | Out-Null
$chaptered = (Resolve-Path -LiteralPath $Sample -ErrorAction Stop).Path
foreach ($dpi in $Dpis) {
  $profile = Join-Path $env:TEMP ("lanterna-dpi-$dpi-" + [guid]::NewGuid().ToString("N"))
  $app = Start-Lanterna $Exe @("--profile-dir", $profile, "--dpi", "$dpi", "`"$chaptered`"") 6000
  $h = $app.Hwnd
  try {
    if ($h -eq [IntPtr]::Zero) { throw "No player window at DPI $dpi" }
    [void](Focus-Win $h); Start-Sleep 3
    $c = Get-Client $h
    Wiggle $h ([int]($c.W / 2)) ([int]($c.H / 2))
    Press 0x20; Start-Sleep -Milliseconds 400   # Pause on the chaptered fixture.
    $g = Bar-Geom $h ($dpi / 96.0)
    "dpi $dpi : client $($c.W)x$($c.H) winDpi $([NI]::GetDpiForWindow($h)) title '$([NI]::Title($h))'"
    Print-Window $h "$out\dpi$dpi-1-controls.png"
    Press 0x26; Start-Sleep -Milliseconds 150; Print-Window $h "$out\dpi$dpi-2-osd-volume.png"   # Up
    Start-Sleep 1.5
    Move-Client $h $g.SeekX0 $g.SeekCy; Start-Sleep -Milliseconds 100
    Move-Client $h ($g.SeekX0 + ($g.SeekX1 - $g.SeekX0) * 0.6) $g.SeekCy; Start-Sleep 1.8
    Print-Window $h "$out\dpi$dpi-3-seek-hover.png"
    Click-Client $h $g.Settings $g.Cy; Start-Sleep -Milliseconds 450
    if (-not (Get-BarUiaRect $h "GearPanel")) { throw "Gear panel did not open at DPI $dpi" }
    Print-Window $h "$out\dpi$dpi-4-gear.png"
    Press 0x1B; Start-Sleep 0.5
  } finally { Stop-Lanterna $app }
}
