param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe")
. "$PSScriptRoot\Input.ps1"
$app = Start-Lanterna $Exe @("--profile-dir", "$env:TEMP\lanterna-resize-profile", "`"C:\WebDev\lanterna\samples\h264-1080p.mp4`"")
$h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep 2
  foreach ($sz in @(@(1200,700), @(900,600), @(1800,1000))) {
    $r = Get-WinRect $h
    [NI]::SetWindowPos([IntPtr]$h, [IntPtr]::Zero, $r.L, $r.T, $sz[0], $sz[1], 0x4) | Out-Null; Start-Sleep 1
    Wiggle $h 300 300; Start-Sleep 0.7
    $r = Get-WinRect $h; $c = Get-Client $h
    "requested $($sz -join 'x') -> window $($r.R-$r.L)x$($r.B-$r.T) client $($c.W)x$($c.H)"
    Shot-Window $h "$PSScriptRoot\screenshots\resize-$($sz[0]).png"
    Check "bar visible at $($sz[0])" (Bar-Visible $h)
  }
} finally { Stop-Lanterna $app }
