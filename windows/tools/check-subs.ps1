# Pixel check that subtitles stay above the control bar while it is shown and return to their normal
# position when it hides: embedded ASS track, external UTF-8 .srt, fullscreen, settings panel, 360 video, PiP.
# Captures use PrintWindow on the player's own window only (tools\screenshots\subs). Throw-away profiles.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples")
. "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System; using System.Drawing; using System.Drawing.Imaging;
public static class SubScan {
  // Lowest row y0 <= y < y1 with at least minCount near-white pixels in columns x0..x1 (subtitle fill); -1 if none.
  public static int BottomWhiteRow(Bitmap b, int x0, int x1, int y0, int y1, int minCount) {
    var d = b.LockBits(new Rectangle(0, 0, b.Width, b.Height), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
    int best = -1;
    {
      byte[] row = new byte[d.Stride];
      for (int y = Math.Min(y1, b.Height) - 1; y >= y0; y--) {
        System.Runtime.InteropServices.Marshal.Copy(IntPtr.Add(d.Scan0, y * d.Stride), row, 0, d.Stride);
        int n = 0;
        for (int x = x0; x < Math.Min(x1, b.Width); x++) { int i = x * 4; if (row[i] >= 248 && row[i + 1] >= 248 && row[i + 2] >= 248) n++; }
        if (n >= minCount) { best = y; break; }
      }
    }
    b.UnlockBits(d); return best;
  }
}
"@ -ReferencedAssemblies System.Drawing
$shots = "$PSScriptRoot\screenshots\subs"; New-Item -ItemType Directory -Force $shots | Out-Null
$work = "$env:TEMP\lanterna-subs-media"; Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force $work | Out-Null
$ass = (Get-Content "$Sample\subs.ass" -Raw) -replace "0:00:01\.00,0:00:05\.00", "0:00:00.50,1:00:00.00"
$srt = "1`r`n00:00:00,500 --> 01:00:00,000`r`nLanterna - sottotitolo SRT: perche` e` cosi`?`r`n"
function Prep($name, $src, $ext) {
  $d = "$work\$name"; New-Item -ItemType Directory -Force $d | Out-Null
  Copy-Item "$Sample\$src" "$d\clip$([IO.Path]::GetExtension($src))"
  if ($ext -eq "ass") { [IO.File]::WriteAllText("$d\clip.ass", $ass, (New-Object Text.UTF8Encoding $true)) }
  else { [IO.File]::WriteAllText("$d\clip.srt", $srt, (New-Object Text.UTF8Encoding $true)) }
  (Get-ChildItem $d -Filter "clip.m*" | Select-Object -First 1).FullName
}
$Gap = 3   # px of tolerance between the text and the bar's top edge

# Subtitle bottom (window-bitmap px) in a PrintWindow capture; $limit = last client row to look at.
function Sub-Bottom($bmp, $h, $limitClientY, $from = 0.75) {
  $c = Get-Client $h; $r = Get-WinRect $h; $ox = $c.L - $r.L; $oy = $c.T - $r.T
  $x0 = $ox + [int]($c.W * 0.30); $x1 = $ox + [int]($c.W * 0.70)
  $y = [SubScan]::BottomWhiteRow($bmp, $x0, $x1, $oy + [int]($c.H * $from), $oy + $limitClientY, 6)
  if ($y -lt 0) { -1 } else { $y - $oy }
}
function Capture($h, $path) {
  Print-Window $h $path; $b = New-Object System.Drawing.Bitmap $path; $b
}
function Run-Case($name, $file, [string[]]$extra, [scriptblock]$setup, [switch]$NeedS, [switch]$Pip, [switch]$ClosePanel) {
  "--- $name"
  $prof = "$env:TEMP\lanterna-subs-$name"; Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue
  $app = Start-Lanterna $Exe (@("--profile-dir", $prof) + $extra + @("`"$file`""))
  $h = $app.Hwnd
  try {
    if ($h -eq [IntPtr]::Zero) { Check "$name window appears" $false; return }
    [void](Focus-Win $h); Start-Sleep -Milliseconds 1500
    if ($NeedS) { Press 0x53; Start-Sleep -Milliseconds 300 }
    if ($setup) { & $setup $h }
    $c = Get-Client $h; $s = [NI]::GetDpiForWindow([IntPtr]$h) / 96.0
    $from = if ($Pip) { 0.4 } else { 0.75 }
    $barDip = if ($Pip) { 48 + 8 } else { 60 + 16 }
    $barTop = [int]($c.H - $barDip * $s)
    Wiggle $h 300 300; Start-Sleep -Milliseconds 500
    $b = Capture $h "$shots\$name-bar.png"; $vis = Sub-Bottom $b $h $barTop $from; $b.Dispose()
    "bar visible: subtitle bottom y=$vis, bar top y=$barTop"
    if ($vis -lt 0) { Press 0x53; Start-Sleep -Milliseconds 300; Wiggle $h 310 300; Start-Sleep -Milliseconds 400
      $b = Capture $h "$shots\$name-bar.png"; $vis = Sub-Bottom $b $h $barTop $from; $b.Dispose(); "retry after S: bottom y=$vis" }
    Check "$name subtitle is drawn" ($vis -gt 0)
    $limitNote = "text clipped at the bar edge counts as overlap: bottom must be at least $Gap px above y=$barTop"
    Check "$name subtitle sits above the bar" ($vis -gt 0 -and $vis -le $barTop - $Gap)
    # wait for the idle hide (2 s + fade); the pointer moves off the bar first
    if ($ClosePanel) { Press 0x1B; Start-Sleep -Milliseconds 400 }
    Move-Client $h 60 40
    Start-Sleep -Milliseconds 3200
    $b = Capture $h "$shots\$name-nobar.png"; $hid = Sub-Bottom $b $h $c.H; $b.Dispose()
    "bar hidden: subtitle bottom y=$hid"
    Check "$name subtitle returns to the normal position when the bar hides" ($hid -gt $barTop -and $hid -gt $vis)
    Wiggle $h 70 50; Start-Sleep -Milliseconds 600
    $b = Capture $h "$shots\$name-bar-again.png"; $vis2 = Sub-Bottom $b $h $barTop $from; $b.Dispose()
    Check "$name subtitle lifts again when the bar returns" ($vis2 -gt 0 -and $vis2 -le $barTop - $Gap)
  } finally { Stop-Lanterna $app }
}

# Embedded ASS track of the multi-audio sample (cues 1-5 s and 6-10 s: seek to the start first).
$prof0 = "$env:TEMP\lanterna-subs-mkv"; Remove-Item $prof0 -Recurse -Force -ErrorAction SilentlyContinue
"--- embedded-ass"
$app = Start-Lanterna $Exe @("--profile-dir", $prof0, "`"$Sample\multi-audio-subs.mkv`""); $h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep -Milliseconds 1200; Press 0x53; Start-Sleep -Milliseconds 200
  $c = Get-Client $h; $s = [NI]::GetDpiForWindow([IntPtr]$h) / 96.0; $barTop = [int]($c.H - 76 * $s)
  Wiggle $h 300 300; Start-Sleep -Milliseconds 400
  $b = Capture $h "$shots\embedded-ass-bar.png"; $vis = Sub-Bottom $b $h $barTop $from; $b.Dispose()
  "bar visible: subtitle bottom y=$vis, bar top y=$barTop"
  Check "embedded-ass subtitle sits above the bar" ($vis -gt 0 -and $vis -le $barTop - $Gap)
  Start-Sleep -Milliseconds 2300
  $b = Capture $h "$shots\embedded-ass-nobar.png"; $hid = Sub-Bottom $b $h $c.H; $b.Dispose()
  "bar hidden: subtitle bottom y=$hid"
  Check "embedded-ass subtitle returns to the normal position" ($hid -gt $barTop -and $hid -gt $vis)
} finally { Stop-Lanterna $app }

Run-Case "srt" (Prep "srt" "h264-1080p.mp4" "srt") @() $null
Run-Case "ass-external" (Prep "ass" "h264-1080p.mp4" "ass") @() $null
Run-Case "fullscreen" (Prep "fs" "h264-1080p.mp4" "srt") @() { param($h) Letter 'F'; Start-Sleep -Milliseconds 1000 }
Run-Case "settings" (Prep "set" "h264-1080p.mp4" "srt") @() { param($h) Press-With 0x11 0xBC; Start-Sleep -Milliseconds 800 } -ClosePanel
Run-Case "v360" (Prep "v360" "360-equirect-mono.mp4" "srt") @() $null
Run-Case "pip" (Prep "pip" "h264-1080p.mp4" "srt") @() { param($h) Letter 'I'; Start-Sleep -Milliseconds 1000 } -Pip

"fails: $script:Fails"
