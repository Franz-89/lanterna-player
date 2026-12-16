# Live-resize flicker check: resizes the player continuously for ~3 s (real mouse drag on the bottom-right border,
# and a SetWindowPos loop) while harness\ResizeCapture.cs copies the window rect from the screen at high rate and
# flags frames with uniform white, an all-black client area while a video shows, or a video edge more than 8 px
# away from where it should be for more than 2 consecutive frames (reported; the check fails only above 30 px, about
# two frame periods of motion at the peak drag speed, because mpv redraws at the video's own frame pacing). States: playing, paused, empty.
# Output (csv per run, representative frames, contact sheets) goes to tools\screenshots\resize\.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Tag = "", [string[]]$States = @("playing", "paused", "empty"), [string[]]$Modes = @("drag", "setpos"))
. "$PSScriptRoot\Input.ps1"
$Exe = (Resolve-Path $Exe).Path
$video = (Resolve-Path "$PSScriptRoot\..\..\samples\h264-1080p.mp4").Path
$out = "$PSScriptRoot\screenshots\resize"; New-Item -ItemType Directory -Force $out | Out-Null
$bin = "$PSScriptRoot\bin"; New-Item -ItemType Directory -Force $bin | Out-Null
$dll = "$bin\ResizeCapture.dll"
if (-not (Test-Path $dll) -or (Get-Item $dll).LastWriteTime -lt (Get-Item "$PSScriptRoot\harness\ResizeCapture.cs").LastWriteTime) {
  & C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe -nologo -target:library -out:$dll -r:System.Drawing.dll "$PSScriptRoot\harness\ResizeCapture.cs"
}
Add-Type -Path $dll
$profile = Join-Path $env:TEMP "lanterna-resize-prof-$PID"

foreach ($state in $States) {
  foreach ($mode in $Modes) {
    $a = @("--profile-dir", "$profile-$state-$mode"); if ($state -ne "empty") { $a += "`"$video`"" }
    $app = Start-Lanterna $Exe $a; $h = $app.Hwnd
    try {
      Start-Sleep 2.5; [void](Focus-Win $h)
      [void][NI]::SetWindowPos([IntPtr]$h, [IntPtr]::Zero, 80, 60, 900, 600, 0x14); Start-Sleep 1
      if ($state -eq "paused") { Press 0x20; Start-Sleep 0.8 }
      $cpu0 = $app.Proc.TotalProcessorTime.TotalMilliseconds
      $vw = if ($state -eq "empty") { 0 } else { 1920 }; $vh = if ($state -eq "empty") { 0 } else { 1080 }
      $res = [ResizeCapture]::Run([IntPtr]$h, [uint32]$app.Proc.Id, $mode, 3000, $vw, $vh, $out, "$Tag$state-$mode")
      $cpu = ($app.Proc.TotalProcessorTime.TotalMilliseconds - $cpu0) / 3000 * 100
      Write-Host $res.TrimEnd(); Write-Host ("  player CPU during the 3 s run: {0:F0} % of one core" -f $cpu)
      $bad = ($res -match "white-frames=([1-9])") -or ($res -match "all-black-frames=([1-9])") -or ($res -match "max-edge-err=(\d\d\d+|[3-9]\d)px") -or ($res -match "ABORT")
      Check "resize $state/$mode without flicker" (-not $bad)
    } finally { Stop-Lanterna $app }
  }
}
Remove-Item "$profile*" -Recurse -Force -ErrorAction SilentlyContinue
"failures: $script:Fails"
