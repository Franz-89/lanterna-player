# UI Automation check: lists the element tree, invokes play/pause, sets the sliders and drives the settings panel.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples")
. "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$UIA = [System.Windows.Automation.AutomationElement]; $Scope = [System.Windows.Automation.TreeScope]
function Child($root, [string]$id) {
  $c = New-Object System.Windows.Automation.PropertyCondition ($UIA::AutomationIdProperty), $id
  $root.FindFirst($Scope::Descendants, $c)
}
$profile = "$env:TEMP\lanterna-uia-profile"; Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
$app = Start-Lanterna $Exe @("--profile-dir", $profile, "`"$Sample\multi-audio-subs.mkv`"")
$h = $app.Hwnd
try {
  if ($h -eq [IntPtr]::Zero) { Check "window appears" $false; return }
  [void](Focus-Win $h);  Start-Sleep -Milliseconds 2500
  $root = $UIA::FromHandle($h)
  # wait until the file is loaded: the bar only exists with media
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.ElapsedMilliseconds -lt 8000 -and -not (Child $root "Seek")) { Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 500
  "--- element tree"
  foreach ($e in $root.FindAll($Scope::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
    "{0,-20} {1,-28} {2}" -f $e.Current.ControlType.ProgrammaticName.Replace('ControlType.', ''), $e.Current.Name, $e.Current.AutomationId
  }
  $play = Child $root "PlayPause"
  Check "play/pause button exposed (Italian name)" ($play -and $play.Current.Name -eq "Pausa")
  $inv = $play.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
  $inv.Invoke(); Start-Sleep -Milliseconds 500
  Check "Invoke pauses (name becomes Riproduci)" ((Child $root "PlayPause").Current.Name -eq "Riproduci")
  $inv.Invoke(); Start-Sleep -Milliseconds 500
  Check "Invoke resumes" ((Child $root "PlayPause").Current.Name -eq "Pausa")

  $seek = (Child $root "Seek").GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
  Check "seek range is the duration" ([Math]::Abs($seek.Current.Maximum - 20) -lt 0.5)
  $seek.SetValue(12.0); Start-Sleep -Milliseconds 800
  Check "seek via RangeValue" ([Math]::Abs($seek.Current.Value - 12) -lt 2.0)
  $vol = (Child $root "Volume").GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
  $vol.SetValue(40.0); Start-Sleep -Milliseconds 500
  Check "volume via RangeValue" ([Math]::Abs((Child $root "Volume").GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern).Current.Value - 40) -lt 1.0)
  Check "mute button reflects state" ((Child $root "Mute").Current.Name -eq "Disattiva audio")

  # settings panel
  Press-With 0x11 0xBC; Start-Sleep -Milliseconds 800
  $panel = Child $root "SettingsPanel"
  Check "settings panel exposed" ($null -ne $panel)
  "--- settings"
  foreach ($e in $panel.FindAll($Scope::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
    "{0,-20} {1,-28} {2}" -f $e.Current.ControlType.ProgrammaticName.Replace('ControlType.', ''), $e.Current.Name, $e.Current.AutomationId
  }
  $remember = Child $root "Setting3"
  $tog = $remember.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
  $before = $tog.Current.ToggleState; $tog.Toggle(); Start-Sleep -Milliseconds 400
  Check "toggle pattern flips the switch" ($tog.Current.ToggleState -ne $before)
  $choice = Child $root "Setting2Choice2"
  $choice.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Select(); Start-Sleep -Milliseconds 400
  Check "selection item selects the choice" ((Child $root "Setting2Choice2").GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected)
  $saved = Get-Content "$profile\settings.toml" -Raw
  Check "changes persisted" ($saved -match 'subtitle_mode = "off"' -and $saved -match 'remember_position = false')
  (Child $root "SettingsClose").GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); Start-Sleep -Milliseconds 600
  Check "close button closes the panel" ($null -eq (Child $root "SettingsPanel"))
} finally { Stop-Lanterna $app }
"fails: $script:Fails"
