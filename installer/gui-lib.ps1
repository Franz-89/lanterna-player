# UI Automation helpers to drive the real Inno Setup wizard / uninstaller. Dot-source: . installer\gui-lib.ps1
# Only windows of installer/uninstaller processes are ever touched or captured.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
. (Join-Path (Split-Path -Parent $PSScriptRoot) 'windows\tools\Input.ps1')
$script:ShotDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'windows\tools\screenshots\checks'
New-Item -ItemType Directory -Force $script:ShotDir | Out-Null
$AE = [System.Windows.Automation.AutomationElement]
$TS = [System.Windows.Automation.TreeScope]

function Get-InstallerPids {
  (Get-Process | Where-Object { $_.Name -like 'Lanterna-Setup*' -or $_.Name -like 'unins0*' -or $_.Name -like 'is-*' -or $_.Name -like '*.tmp' } | ForEach-Object { $_.Id })
}
# Top-level windows (UIA elements) of installer processes.
function Get-InstWindows {
  $pids = @(Get-InstallerPids)
  $kids = $AE::RootElement.FindAll($TS::Children, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($w in $kids) { if ($pids -contains $w.Current.ProcessId) { $w } }
}
function Wait-InstWindow([string]$NameLike = '*', [int]$TimeoutMs = 30000) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
    foreach ($w in Get-InstWindows) { if ($w.Current.Name -like $NameLike -and -not $w.Current.IsOffscreen) { return $w } }
    Start-Sleep -Milliseconds 300
  }
  $null
}
function Dump-Win($w) {
  "== WINDOW '$($w.Current.Name)' class=$($w.Current.ClassName) rect=$($w.Current.BoundingRectangle)"
  $all = $w.FindAll($TS::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) {
    $c = $e.Current
    if ($c.IsOffscreen) { continue }
    $state = ''
    try { $tp = $e.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern); $state = " toggle=$($tp.Current.ToggleState)" } catch {}
    try { $vp = $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern); $state += " value='$($vp.Current.Value)'" } catch {}
    $en = if ($c.IsEnabled) { '' } else { ' [disabled]' }
    $df = if ($c.HasKeyboardFocus) { ' [focus]' } else { '' }
    "  {0} '{1}'{2}{3}{4}" -f $c.ControlType.ProgrammaticName.Replace('ControlType.',''), ($c.Name -replace "`r?`n", ' / '), $state, $en, $df
  }
}
function Shot-InstWin($w, [string]$name) {
  $h = [IntPtr]$w.Current.NativeWindowHandle
  $pid2 = [uint32]0; [void][NO]::GetWindowThreadProcessId($h, [ref]$pid2)
  if (@(Get-InstallerPids) -notcontains [int]$pid2) { "REFUSED capture: window not ours"; return }
  $path = Join-Path $script:ShotDir $name
  Print-Window $h $path
  $path
}
function Find-Child($w, [string]$name, [string]$type = $null) {
  $all = $w.FindAll($TS::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) {
    if ($e.Current.IsOffscreen) { continue }
    if (($e.Current.Name -replace '&', '') -like $name) {
      if (-not $type -or $e.Current.ControlType.ProgrammaticName -eq "ControlType.$type") { return $e }
    }
  }
  $null
}
function Invoke-Btn($w, [string]$name) {
  $e = Find-Child $w $name 'Button'
  if (-not $e) { "NOT FOUND button $name"; return $false }
  try { $e.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() } catch { "invoke failed: $_"; return $false }
  $true
}

# Inno's Delphi controls show as Pane; click them with BM_CLICK on their own HWND (no mouse movement).
function Click-Ctl($w, [string]$name) {
  $e = Find-Child $w $name
  if (-not $e) { "NOT FOUND control $name"; return $false }
  $h = [IntPtr]$e.Current.NativeWindowHandle
  if ($h -eq [IntPtr]::Zero) { "no hwnd for $name"; return $false }
  [void][NI]::PostMessage($h, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # BM_CLICK
  $true
}
function Ctl-Info($w, [string]$name) { $e = Find-Child $w $name; if ($e) { "hwnd=$($e.Current.NativeWindowHandle) class=$($e.Current.ClassName)" } }
