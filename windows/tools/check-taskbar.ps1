# Check 3: taskbar thumbnail toolbar. Hovers Lanterna's own taskbar button, captures only the thumbnail popup rect.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Step = 'all')
. "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$AE = [System.Windows.Automation.AutomationElement]; $TS = [System.Windows.Automation.TreeScope]
$out = "$PSScriptRoot\screenshots\checks"; $profile = "$env:TEMP\lanterna-tb-profile"; Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
function Find-TaskButton {
  $tray = $AE::RootElement.FindFirst($TS::Children, (New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, 'Shell_TrayWnd')))
  if (-not $tray) { return $null }
  $all = $tray.FindAll($TS::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) { if ($e.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' -and $e.Current.Name -like '*Lanterna*') { return $e } }
  $null
}
function Find-Thumb {
  $kids = $AE::RootElement.FindAll($TS::Children, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($w in $kids) { if ($w.Current.ClassName -like 'TaskListThumbnailWnd*' -and -not $w.Current.IsOffscreen) { return $w } }
  $null
}
function Dump-Tree($e, $depth = 0) {
  if ($depth -gt 6) { return }
  $c = $e.Current; ("  " * $depth) + "$($c.ControlType.ProgrammaticName.Replace('ControlType.','')) '$($c.Name)' class=$($c.ClassName) rect=$($c.BoundingRectangle)"
  $ch = $e.FindAll($TS::Children, [System.Windows.Automation.Condition]::TrueCondition); foreach ($x in $ch) { Dump-Tree $x ($depth + 1) }
}
function Hover-Thumb($btn) {
  $r = $btn.Current.BoundingRectangle; $cx = [int]($r.X + $r.Width / 2); $cy = [int]($r.Y + $r.Height / 2)
  [NI]::Move($cx - 30, $cy - 30); Start-Sleep -Milliseconds 200; [NI]::Move($cx, $cy); Start-Sleep -Milliseconds 100; [NI]::Move($cx + 2, $cy + 1)
  $sw = [Diagnostics.Stopwatch]::StartNew(); $t = $null
  while ($sw.ElapsedMilliseconds -lt 5000 -and -not $t) { Start-Sleep -Milliseconds 250; $t = Find-Thumb }
  Start-Sleep -Milliseconds 600; $t
}
function Shot-Rect($rect, $path) {
  $bmp = New-Object System.Drawing.Bitmap ([int]$rect.Width), ([int]$rect.Height)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen([int]$rect.X, [int]$rect.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($path); $bmp.Dispose()
}
$app = Start-Lanterna $Exe @("--profile-dir", $profile, "`"C:\WebDev\lanterna\samples\h264-1080p.mp4`"") 6000
try {
  Start-Sleep 3
  $btn = Find-TaskButton
  if (-not $btn) { "taskbar button NOT found"; return }
  "button: '$($btn.Current.Name)' rect=$($btn.Current.BoundingRectangle)"
  $t = Hover-Thumb $btn
  if (-not $t) { "thumbnail popup NOT found"; return }
  "popup: class=$($t.Current.ClassName) rect=$($t.Current.BoundingRectangle) pid=$($t.Current.ProcessId)"
  Dump-Tree $t
  Shot-Rect $t.Current.BoundingRectangle "$out\tb-1-thumb.png"
} finally { Stop-Lanterna $app; [NI]::Move(10, 10) }
