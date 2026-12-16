# Check 2b: simulate a monitor change by sending WM_DPICHANGED to the main window and capture after each step.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe")
. "$PSScriptRoot\Input.ps1"
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class DC {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static void Send(IntPtr h, int dpi, int l, int t, int w, int ht) {
    R r = new R(); r.L = l; r.T = t; r.Rr = l + w; r.B = t + ht;
    IntPtr p = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(R))); Marshal.StructureToPtr(r, p, false);
    SendMessage(h, 0x02E0, (IntPtr)((dpi << 16) | dpi), p); Marshal.FreeHGlobal(p);
  }
}
"@
$out = "$PSScriptRoot\screenshots\checks"; $profile = "$env:TEMP\lanterna-dpic-profile"; Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
$app = Start-Lanterna $Exe @("--profile-dir", $profile, "`"C:\WebDev\lanterna\samples\multi-audio-subs.mkv`"") 6000
$h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep 3
  $r0 = Get-WinRect $h; $d0 = [NI]::GetDpiForWindow($h)
  "start: rect $($r0.L),$($r0.T) $($r0.R-$r0.L)x$($r0.B-$r0.T) dpi $d0"
  Wiggle $h 400 300; Start-Sleep 0.5; Print-Window $h "$out\dpic-0-start.png"
  $base = @{ L = $r0.L; T = $r0.T; W = ($r0.R - $r0.L); H = ($r0.B - $r0.T) }
  foreach ($nd in 96, 192, 144) {
    $f = $nd / $d0; $w = [int]($base.W * $f); $ht = [int]($base.H * $f)
    [DC]::Send($h, $nd, $base.L, $base.T, $w, $ht); Start-Sleep 1.5
    $r = Get-WinRect $h
    "to $nd : suggested ${w}x$ht at $($base.L),$($base.T) -> actual $($r.L),$($r.T) $($r.R-$r.L)x$($r.B-$r.T) windowDpi $([NI]::GetDpiForWindow($h))"
    [void](Focus-Win $h); Wiggle $h 300 250; Start-Sleep 0.6
    Print-Window $h "$out\dpic-$nd.png"
    Press 0x26; Start-Sleep -Milliseconds 200; Print-Window $h "$out\dpic-$nd-osd.png"
  }
} finally { Stop-Lanterna $app }
