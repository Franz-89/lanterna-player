# Real OLE drag-and-drop of a file onto the player, using a compiled harness (tools\harness\DragSource.cs) that
# starts DoDragDrop from a real mouse-down (SendInput) and releases over the player. PASS/FAIL per case.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe")
. "$PSScriptRoot\Input.ps1"
$Exe = (Resolve-Path $Exe).Path
$samples = (Resolve-Path "$PSScriptRoot\..\..\samples").Path
$drop = "$samples\h264-1080p.mp4"; $other = "$samples\multi-audio-subs.mkv"
$bin = "$PSScriptRoot\bin"; New-Item -ItemType Directory -Force $bin | Out-Null
$harness = "$bin\DragSource.exe"
if (-not (Test-Path $harness) -or (Get-Item $harness).LastWriteTime -lt (Get-Item "$PSScriptRoot\harness\DragSource.cs").LastWriteTime) {
  & C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe -nologo -target:exe -out:$harness -r:System.Windows.Forms.dll -r:System.Drawing.dll "$PSScriptRoot\harness\DragSource.cs"
}
$profile = Join-Path $env:TEMP "lanterna-drop-profile-$PID"

function Run-Harness([int]$x, [int]$y, [bool]$self) {
  $out = Join-Path $env:TEMP "drag-out-$PID.txt"; Remove-Item $out -ErrorAction SilentlyContinue
  $a = @("`"$drop`"", $x, $y); if ($self) { $a += "self" }
  $p = Start-Process $harness -ArgumentList $a -PassThru -RedirectStandardOutput $out -WindowStyle Hidden
  if (-not $p.WaitForExit(30000)) { Stop-Process -Id $p.Id -Force; return "timeout" }
  (Get-Content $out -ErrorAction SilentlyContinue) -join " "
}
function Wait-Title($h, [string]$needle, [int]$ms = 6000) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.ElapsedMilliseconds -lt $ms) { if ([NI]::Title([IntPtr]$h) -like "*$needle*") { return $true }; Start-Sleep -Milliseconds 100 }
  $false
}

try {
  # 0. The harness itself: a drop onto a second AllowDrop form of its own.
  $r = Run-Harness 900 500 $true; Write-Host $r
  Check "harness: control target receives the dropped file" ($r -match [regex]::Escape("received=$drop"))

  foreach ($case in @("empty", "playing")) {
    $args2 = @("--profile-dir", "$profile-$case"); if ($case -eq "playing") { $args2 += "`"$other`"" }
    $app = Start-Lanterna $Exe $args2
    $h = $app.Hwnd
    try {
      if ($case -eq "playing") { [void](Wait-Title $h "multi-audio" 8000); Start-Sleep 2 } else { Start-Sleep 1.5 }
      [void](Focus-Win $h)
      $before = [NI]::Title([IntPtr]$h)
      $c = Get-Client $h; $x = $c.L + [int]($c.W * 0.5); $y = $c.T + [int]($c.H * 0.4)
      if (-not [NO]::Owned($x, $y, $script:OwnerPid)) { Check "drop ($case): target point is the player" $false; continue }
      Write-Host "$case before: '$before'"
      $r = Run-Harness $x $y $false; Write-Host $r
      $ok = Wait-Title $h "h264-1080p" 8000
      Write-Host "$case after: '$([NI]::Title([IntPtr]$h))'"
      Check "drop ($case): file dropped on the player opens (title follows)" $ok
    } finally { Stop-Lanterna $app }
  }
} finally {
  Remove-Item "$profile-*" -Recurse -Force -ErrorAction SilentlyContinue
}
"failures: $script:Fails"
