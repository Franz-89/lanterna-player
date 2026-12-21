# Check 2: UI at several DPI scales (--dpi flag) with PrintWindow captures of the player's own window only.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [int[]]$Dpis = @(96, 120, 144, 192))
. "$PSScriptRoot\Input.ps1"
$out = "$PSScriptRoot\screenshots\checks"; New-Item -ItemType Directory -Force $out | Out-Null
$sample = "C:\WebDev\lanterna\samples\multi-audio-subs.mkv"
foreach ($dpi in $Dpis) {
  $profile = "$env:TEMP\lanterna-dpi-profile-$dpi"; Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
  $app = Start-Lanterna $Exe @("--profile-dir", $profile, "--dpi", "$dpi", "`"$sample`"") 6000
  $h = $app.Hwnd
  try {
    if ($h -eq [IntPtr]::Zero) { "dpi $dpi : no window"; continue }
    [void](Focus-Win $h); Start-Sleep 3
    $c = Get-Client $h; $g = Bar-Geom $h ($dpi / 96.0)
    "dpi $dpi : client $($c.W)x$($c.H) winDpi $([NI]::GetDpiForWindow($h)) title '$([NI]::Title($h))'"
    Wiggle $h 400 300; Start-Sleep 0.5
    Print-Window $h "$out\dpi$dpi-1-controls.png"
    Press 0x26; Start-Sleep -Milliseconds 150; Print-Window $h "$out\dpi$dpi-2-osd-volume.png"   # Up
    Start-Sleep 1.5; Wiggle $h 420 310
    Move-Client $h $g.SeekX0 $g.SeekCy; Start-Sleep -Milliseconds 100
    Move-Client $h ($g.SeekX0 + ($g.SeekX1 - $g.SeekX0) * 0.6) $g.SeekCy; Start-Sleep 1.8
    Print-Window $h "$out\dpi$dpi-3-seek-hover.png"
    Press-With 0x11 0xBC; Start-Sleep 1.0   # Ctrl+,
    Print-Window $h "$out\dpi$dpi-4-settings.png"
    Press 0x1B; Start-Sleep 0.5
  } finally { Stop-Lanterna $app }
}
