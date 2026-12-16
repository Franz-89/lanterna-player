# Quick manual smoke run: start the player with a file, capture the window after a delay.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$File = "C:\WebDev\lanterna\samples\h264-1080p.mp4", [string]$Name = "smoke", [int]$Wait = 2500, [string[]]$Extra = @())
. "$PSScriptRoot\Input.ps1"
$shots = "$PSScriptRoot\screenshots"
$app = Start-Lanterna $Exe (@("--profile-dir", "$env:TEMP\lanterna-smoke-profile", "`"$File`"") + $Extra)
try {
  if ($app.Hwnd -eq [IntPtr]::Zero) { "NO WINDOW"; return }
  [void](Focus-Win $app.Hwnd); Start-Sleep -Milliseconds $Wait
  Wiggle $app.Hwnd 400 300; Start-Sleep -Milliseconds 700
  Shot-Window $app.Hwnd "$shots\$Name.png"
  "title: " + [NI]::Title($app.Hwnd)
  $c = Get-Client $app.Hwnd; "client: $($c.W)x$($c.H) at $($c.L),$($c.T)"
} finally { Stop-Lanterna $app }
