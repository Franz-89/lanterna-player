# Empty state, damaged file and file drag-and-drop (WM_DROPFILES) checks.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe")
. "$PSScriptRoot\Input.ps1"
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class Drop {
  [DllImport("user32.dll")] public static extern IntPtr PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("kernel32.dll")] public static extern IntPtr GlobalAlloc(uint f, UIntPtr n);
  [DllImport("kernel32.dll")] public static extern IntPtr GlobalLock(IntPtr h);
  [DllImport("kernel32.dll")] public static extern bool GlobalUnlock(IntPtr h);
  public static void Send(IntPtr hwnd, string path) {
    byte[] b = Encoding.Unicode.GetBytes(path + "\0\0");
    int total = 20 + b.Length;
    IntPtr h = GlobalAlloc(0x42, (UIntPtr)total); IntPtr p = GlobalLock(h);
    Marshal.WriteInt32(p, 0, 20); Marshal.WriteInt32(p, 16, 1);  // DROPFILES: pFiles=20, fWide=1
    Marshal.Copy(b, 0, IntPtr.Add(p, 20), b.Length); GlobalUnlock(h);
    PostMessage(hwnd, 0x233, h, IntPtr.Zero);
  }
}
"@
$shots = "$PSScriptRoot\screenshots\states"; $profile = "$env:TEMP\lanterna-states-profile"
Remove-Item $profile -Recurse -Force -ErrorAction SilentlyContinue
$app = Start-Lanterna $Exe @("--profile-dir", $profile); $h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep 1.5; Wiggle $h
  Shot $h "$shots\empty.png"; Check "empty window title" ([NI]::Title($h) -eq "Lanterna")
  [Drop]::Send($h, "C:\WebDev\lanterna\samples\h264-1080p.mp4"); Start-Sleep 2.5
  Check "drop opens the file" ([NI]::Title($h) -like "h264-1080p*")
  [Drop]::Send($h, "C:\WebDev\lanterna\samples\truncated.mp4"); Start-Sleep 2.5; Wiggle $h
  Shot $h "$shots\error-file.png"; "title after damaged file: " + [NI]::Title($h)
  Check "process alive after damaged file" (-not $app.Proc.HasExited)
  Press-With 0x11 0x4F; Start-Sleep 1.5
  Shot-Window $h "$shots\open-dialog.png"
  $dlg = Get-Process | Where-Object { $_.MainWindowTitle -like "Apri*" -or $_.MainWindowTitle -like "Open*" } | Select-Object -First 1
  Check "Ctrl+O shows a dialog" ($null -ne $dlg -or [NI]::GetForegroundWindow() -ne [IntPtr]$h)
  Press 0x1B; Start-Sleep 0.5
} finally { Stop-Lanterna $app }
"fails=$script:Fails"
