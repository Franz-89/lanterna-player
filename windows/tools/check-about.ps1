# Real-input check of the About panel: menu entry, layout captures (PrintWindow of our own window only) at the
# given DPI values, UI Automation tree, scrolling, Esc, "Apri le licenze" opening Explorer on the licences folder.
# The Explorer window the app opens is found through Shell.Application and closed with its own COM Quit().
# Usage: check-about.ps1 [-Exe <lanterna.exe>] [-Dpis 0,96,144]   (0 = the system scale)
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples",
      [int[]]$Dpis = @(0, 96, 144), [string]$Out = "$PSScriptRoot\screenshots\about")
. "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$UIA = [System.Windows.Automation.AutomationElement]; $Scope = [System.Windows.Automation.TreeScope]
function Child($root, [string]$id) {
  $c = New-Object System.Windows.Automation.PropertyCondition ($UIA::AutomationIdProperty), $id
  $root.FindFirst($Scope::Descendants, $c)
}
function Invoke-Pattern($el) { $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern) }
$DOWN = 0x28; $ENTER = 0x0D; $ESC = 0x1B; $END = 0x23; $KHOME = 0x24; $TAB = 0x09
$Exe = (Resolve-Path $Exe).Path
$licDir = Join-Path (Split-Path $Exe -Parent) "licenses"
$licDir = $licDir.TrimEnd('\')
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class FW {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  // Visible top-level windows whose title contains `word`: "handle|class|title".
  public static List<string> Titled(string word) {
    var l = new List<string>();
    EnumWindows((h, x) => {
      var t = new StringBuilder(256); GetWindowText(h, t, 256);
      if (IsWindowVisible(h) && t.ToString().IndexOf(word, StringComparison.OrdinalIgnoreCase) >= 0) { var c = new StringBuilder(64); GetClassName(h, c, 64); l.Add(h.ToInt64() + "|" + c + "|" + t); }
      return true; }, IntPtr.Zero);
    return l;
  }
}
"@
# The folder is opened with the user's default folder handler, which is Explorer (class CabinetWClass) on most PCs.
function Folder-Windows { @([FW]::Titled("licenses")) }
function Close-Explorer-Window([int64]$hwnd) {
  $sh = New-Object -ComObject Shell.Application
  foreach ($w in $sh.Windows()) { if ([int64]$w.HWND -eq $hwnd) { $w.Quit(); return $true } }
  $false
}
function Open-About($h) {
  RightClick-Client $h 700 500; Start-Sleep -Milliseconds 500
  foreach ($i in 1..10) { Press $DOWN }
  Press $ENTER; Start-Sleep -Milliseconds 800
}
New-Item -ItemType Directory -Force $Out | Out-Null

foreach ($dpi in $Dpis) {
  "=== dpi $dpi"
  $profile = "$env:TEMP\lanterna-about-profile-$dpi-$PID"; Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
  $args2 = @("--profile-dir", $profile); if ($dpi -gt 0) { $args2 += @("--dpi", "$dpi") }
  $app = Start-Lanterna $Exe ($args2 + "`"$Sample\h264-1080p.mp4`"") 6000
  $h = $app.Hwnd
  try {
    if ($h -eq [IntPtr]::Zero) { Check "window appears (dpi $dpi)" $false; continue }
    [void](Focus-Win $h); Start-Sleep -Milliseconds 2500
    $root = $UIA::FromHandle($h)
    Open-About $h
    $panel = Child $root "AboutPanel"
    Check "About opens from the last menu item (dpi $dpi)" ($null -ne $panel)
    if (-not $panel) { Print-Window $h "$Out\about-dpi$dpi-FAILED.png"; continue }
    Print-Window $h "$Out\about-dpi$dpi-1-top.png"
    $tag = "dpi $dpi"
    Check "panel named 'Informazioni su Lanterna' ($tag)" ($panel.Current.Name -eq "Informazioni su Lanterna")
    $ver = Child $root "AboutVersion"
    Check "version text exposed ($tag)" ($ver -and $ver.Current.Name -match '^Versione \d+\.\d+\.\d+')
    Check "close button exposed ($tag)" ($null -ne (Child $root "AboutClose"))
    $btnLic = Child $root "AboutLicences"; $btnNotes = Child $root "AboutNotices"
    Check "licences button invokable ($tag)" ($btnLic -and $btnLic.Current.Name -eq "Apri le licenze")
    Check "notices button exposed when the file exists ($tag)" ($btnNotes -and $btnNotes.Current.Name -eq "Note sulle terze parti")
    $items = @($panel.FindAll($Scope::Descendants, (New-Object System.Windows.Automation.PropertyCondition ($UIA::ControlTypeProperty), ([System.Windows.Automation.ControlType]::Text))) | Where-Object { $_.Current.AutomationId -like 'AboutItem*' })
    Check "component list exposed ($($items.Count) items, $tag)" ($items.Count -ge 15)
    Check "mpv listed with its licence ($tag)" ($null -ne ($items | Where-Object { $_.Current.Name -match '^mpv, 0\.\d+\.\d+, LGPL' }))
    "first items: " + (($items | Select-Object -First 3 | ForEach-Object { $_.Current.Name }) -join " | ")
    # the control bar made room: the panel does not overlap the bar
    $pr = $panel.Current.BoundingRectangle
    $bar = Child $root "Fullscreen"
    if ($bar) { Check "control bar stays left of the panel ($tag)" ($bar.Current.BoundingRectangle.Right -le $pr.Left + 1) }

    # scrolling: wheel over the panel, then End shows the last entry
    $fits = -not (Child $root ("AboutItem" + ($items.Count - 1))).Current.IsOffscreen
    if ($fits) { "list fits the panel at this size: scroll checks skipped" }
    $c = Get-Client $h
    Move-Client $h ($c.W - 150) ($c.H / 2); Start-Sleep -Milliseconds 100
    Wheel -120; Wheel -120; Start-Sleep -Milliseconds 300
    Print-Window $h "$Out\about-dpi$dpi-2-wheel.png"
    Press $END; Start-Sleep -Milliseconds 400
    Print-Window $h "$Out\about-dpi$dpi-3-end.png"
    $last = Child $root ("AboutItem" + ($items.Count - 1))
    Check "last entry visible after End ($tag)" ($last -and -not $last.Current.IsOffscreen)
    $first = Child $root "AboutItem0"
    if (-not $fits) { Check "first entry scrolled away ($tag)" ($first -and $first.Current.IsOffscreen) }
    Press $KHOME; Start-Sleep -Milliseconds 300
    Check "Home scrolls back ($tag)" (-not (Child $root "AboutItem0").Current.IsOffscreen)

    # Esc closes
    Press $ESC; Start-Sleep -Milliseconds 700
    Check "Esc closes the panel ($tag)" ($null -eq (Child $root "AboutPanel"))

    # settings and about replace each other
    Open-About $h
    Press-With 0x11 0xBC; Start-Sleep -Milliseconds 700
    Check "Ctrl+, swaps About for the settings ($tag)" ((Child $root "AboutPanel") -eq $null -and (Child $root "SettingsPanel") -ne $null)
    Press $ESC; Start-Sleep -Milliseconds 600
    Press-With 0x11 0xBC; Start-Sleep -Milliseconds 600
    Open-About $h
    Check "About replaces the open settings ($tag)" ((Child $root "AboutPanel") -ne $null -and (Child $root "SettingsPanel") -eq $null)
    Press $ESC; Start-Sleep -Milliseconds 700

    if ($dpi -eq $Dpis[0]) {
      # "Apri le licenze": a new window titled "licenses" appears (Explorer, or the default folder handler)
      Open-About $h
      $before = @(Folder-Windows | ForEach-Object { ($_ -split '\|')[0] })
      Press $ENTER   # the first button has the focus
      $found = $null
      $sw = [Diagnostics.Stopwatch]::StartNew()
      while ($sw.ElapsedMilliseconds -lt 8000 -and -not $found) {
        Start-Sleep -Milliseconds 200
        $found = Folder-Windows | Where-Object { $before -notcontains ($_ -split '\|')[0] } | Select-Object -First 1
      }
      $reused = $false
      if (-not $found -and $before.Count) { $found = Folder-Windows | Select-Object -First 1; $reused = $true; "NOTE: a 'licenses' folder window was already open and was reused" }
      if ($found) { "folder window: $found" }
      Check "a folder window titled 'licenses' opened ($licDir)" ($null -ne $found)
      if ($found) {
        $parts = $found -split '\|'
        if ($parts[1] -eq 'CabinetWClass' -and -not $reused) {
          Check "that Explorer window closed through COM Quit" ((Close-Explorer-Window ([int64]$parts[0])) -eq $true)
        } elseif ($reused) { "NOTE: not closing a window that was open before the check" } else { "NOTE: the default folder handler is '$($parts[1])', not Explorer; its window is left open for the user to close" }
      }
      [void](Focus-Win $h); Press $ESC; Start-Sleep -Milliseconds 500
    }
  } finally { Stop-Lanterna $app }
}
"fails: $script:Fails"
