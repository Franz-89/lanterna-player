# Real-input test helpers: SendInput mouse/keyboard + window capture. Dot-source this file.
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class NI {
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] public struct U { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public U u; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct CURSORINFO { public int cbSize, flags; public IntPtr hCursor; public int x, y; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool GetCursorInfo(ref CURSORINFO c);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out int x, out int y);
  public static void Move(int px, int py) {
    int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
    var i = new INPUT[1]; i[0].type = 0;
    i[0].u.mi.dx = (int)Math.Round(px * 65535.0 / (w - 1)); i[0].u.mi.dy = (int)Math.Round(py * 65535.0 / (h - 1));
    i[0].u.mi.dwFlags = 0x0001 | 0x8000; // MOVE | ABSOLUTE
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void Key(ushort vk) {
    var i = new INPUT[2]; i[0].type = 1; i[0].u.ki.vk = vk; i[1].type = 1; i[1].u.ki.vk = vk; i[1].u.ki.flags = 2;
    SendInput(2, i, Marshal.SizeOf(typeof(INPUT)));
  }
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(int x, int y);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
  public static string UnderCursor() { int x, y; GetCursorPos(out x, out y); IntPtr h = WindowFromPoint(x, y); var sb = new System.Text.StringBuilder(64); GetClassName(h, sb, 64); return sb.ToString() + "@" + h.ToInt64().ToString("x"); }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  public static void Raise(IntPtr h) { ShowWindow(h, 9); SetWindowPos(h, (IntPtr)(-1), 0,0,0,0, 0x43); SetWindowPos(h, (IntPtr)(-2), 0,0,0,0, 0x43); SetForegroundWindow(h); }
  public static bool CursorVisible() { var c = new CURSORINFO(); c.cbSize = Marshal.SizeOf(typeof(CURSORINFO)); GetCursorInfo(ref c); return (c.flags & 1) != 0; }
}
"@
[void][NI]::SetProcessDPIAware()
function Get-WinRect($h) { $r = New-Object NI+RECT; [void][NI]::GetWindowRect([IntPtr]$h, [ref]$r); $r }
function Focus-Win($h) { [NI]::Raise([IntPtr]$h); Start-Sleep -Milliseconds 300; if ([NI]::GetForegroundWindow() -ne [IntPtr]$h) { Write-Host "WARN: player is not foreground" } }
function Move-Mouse($x, $y) { [NI]::Move($x, $y) }
# Wiggle: a few real moves around a point inside the window (relative px offsets)
function Wiggle($h, $dx = 100, $dy = 100) {
  $r = Get-WinRect $h
  $cx = $r.L + $dx; $cy = $r.T + $dy
  Move-Mouse $cx $cy; Start-Sleep -Milliseconds 30
  Move-Mouse ($cx + 37) ($cy + 11); Start-Sleep -Milliseconds 30
  Move-Mouse ($cx + 90) ($cy + 25)
}
function Press($vk) { [NI]::Key([uint16]$vk) ; Start-Sleep -Milliseconds 80 }
function Shot($h, $path) {
  $r = Get-WinRect $h; $w = $r.R - $r.L; $ht = $r.B - $r.T
  $bmp = New-Object System.Drawing.Bitmap $w, $ht
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size $w, $ht))
  $g.Dispose(); $bmp.Save($path); $bmp.Dispose()
}
# Mean brightness of the bar strip (bottom 12% of the window); high pill contrast => bar visible.
function Bar-Score($h) {
  $r = Get-WinRect $h; $w = $r.R - $r.L; $ht = $r.B - $r.T
  $sh = [int]($ht * 0.10); $bmp = New-Object System.Drawing.Bitmap $w, $sh
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L, $r.B - $sh - 8, 0, 0, (New-Object System.Drawing.Size $w, $sh)); $g.Dispose()
  # sample a grid; the bar pill draws white-ish text/seek track => count bright pixels
  $n = 0
  for ($y = 0; $y -lt $sh; $y += 3) { for ($x = 0; $x -lt $w; $x += 3) { $c = $bmp.GetPixel($x, $y); if ($c.R -gt 200 -and $c.G -gt 200 -and $c.B -gt 200) { $n++ } } }
  $bmp.Dispose(); $n
}

# True when the overlay bar is drawn: counts near-white pixels (play glyph / seek track) in the bottom-left corner of the window.
function Bar-Visible($h) {
  $r = Get-WinRect $h; $w = 260; $ht = 130
  $bmp = New-Object System.Drawing.Bitmap $w, $ht
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L + 10, $r.B - $ht - 12, 0, 0, (New-Object System.Drawing.Size $w, $ht)); $g.Dispose()
  $n = 0
  for ($y = 0; $y -lt $ht; $y += 2) { for ($x = 0; $x -lt $w; $x += 2) { $c = $bmp.GetPixel($x, $y); if ($c.R -gt 235 -and $c.G -gt 235 -and $c.B -gt 235) { $n++ } } }
  $bmp.Dispose(); return ($n -gt 15)
}
