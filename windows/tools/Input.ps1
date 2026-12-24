# Real-input test helpers for lanterna.exe: SendInput mouse/keyboard, window lookup and DPI-aware captures.
# Dot-source this file:  . "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class NI {
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy; public int mouseData; public uint dwFlags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] public struct U { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public U u; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct CURSORINFO { public int cbSize, flags; public IntPtr hCursor; public int x, y; }
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool GetCursorInfo(ref CURSORINFO c);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out int x, out int y);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);

  static INPUT Mouse(int dx, int dy, int data, uint flags) {
    var i = new INPUT(); i.type = 0; i.u.mi.dx = dx; i.u.mi.dy = dy; i.u.mi.mouseData = data; i.u.mi.dwFlags = flags; return i;
  }
  public static void Move(int px, int py) {
    int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
    var i = new INPUT[1];
    i[0] = Mouse((int)Math.Round(px * 65535.0 / (w - 1)), (int)Math.Round(py * 65535.0 / (h - 1)), 0, 0x0001 | 0x8000);
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void Button(bool down) {
    var i = new INPUT[1]; i[0] = Mouse(0, 0, 0, down ? 0x0002u : 0x0004u);
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void RightButton(bool down) {
    var i = new INPUT[1]; i[0] = Mouse(0, 0, 0, down ? 0x0008u : 0x0010u);
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void Wheel(int delta) {
    var i = new INPUT[1]; i[0] = Mouse(0, 0, delta, 0x0800u);
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void KeyEvent(ushort vk, bool down) {
    var i = new INPUT[1]; i[0].type = 1; i[0].u.ki.vk = vk; i[0].u.ki.flags = down ? 0u : 2u;
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static IntPtr FindMain(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid) { var sb = new StringBuilder(64); GetClassName(h, sb, 64); if (sb.ToString() == "LanternaMain" && IsWindowVisible(h)) { found = h; return false; } }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static string Title(IntPtr h) { var sb = new StringBuilder(256); GetWindowText(h, sb, 256); return sb.ToString(); }
  public static bool CursorVisible() { var c = new CURSORINFO(); c.cbSize = Marshal.SizeOf(typeof(CURSORINFO)); GetCursorInfo(ref c); return (c.flags & 1) != 0; }
  public static void Raise(IntPtr h) {
    ShowWindow(h, 9);
    SetWindowPos(h, (IntPtr)(-1), 0, 0, 0, 0, 0x43); SetWindowPos(h, (IntPtr)(-2), 0, 0, 0, 0, 0x43);
    SetForegroundWindow(h);
  }
}
"@
[void][NI]::SetProcessDPIAware()

$script:Fails = 0
function Check($name, $ok) { if ($ok) { "PASS $name" } else { "FAIL $name"; $script:Fails++ } }

function Start-Lanterna([string]$Exe, [string[]]$AppArgs, [int]$WaitMs = 4000) {
  $p = Start-Process $Exe -ArgumentList $AppArgs -PassThru
  $script:OwnerPid = [uint32]$p.Id
  $sw = [Diagnostics.Stopwatch]::StartNew(); $h = [IntPtr]::Zero
  while ($sw.ElapsedMilliseconds -lt $WaitMs -and $h -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 50; $h = [NI]::FindMain([uint32]$p.Id) }
  [pscustomobject]@{ Proc = $p; Hwnd = $h }
}
function Stop-Lanterna($app) { if ($app -and -not $app.Proc.HasExited) { Stop-Process -Id $app.Proc.Id -Force } }

function Focus-Win($h) {
  foreach ($i in 1..5) { [NI]::Raise([IntPtr]$h); Start-Sleep -Milliseconds 150; if ([NI]::GetForegroundWindow() -eq [IntPtr]$h) { return $true } }
  Write-Host "WARN: player is not foreground"; return $false
}
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class NP { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags); }
"@
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class NO {
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(long pt);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static bool Owned(int x, int y, uint pid) {
    IntPtr w = WindowFromPoint(((long)y << 32) | (uint)x); if (w == IntPtr.Zero) return false;
    uint p; GetWindowThreadProcessId(w, out p); return p == pid;
  }
}
"@
# True when every sampled point of a screen rectangle belongs to a window of the player's own process, so a
# screen capture cannot contain another application (menus and popups of the player count as its own).
function Region-Is-Ours($h, $l, $t, $w, $ht) {
  $pid2 = [uint32]0; [void][NO]::GetWindowThreadProcessId([IntPtr]$h, [ref]$pid2)
  foreach ($fx in 0.02, 0.5, 0.98) { foreach ($fy in 0.02, 0.5, 0.98) {
    if (-not [NO]::Owned([int]($l + $w * $fx), [int]($t + $ht * $fy), $pid2)) { return $false } } }
  $true
}
# Bitmap of a screen rectangle (physical pixels).
function Get-ScreenBitmap($x, $y, $w, $ht) {
  $bmp = New-Object System.Drawing.Bitmap $w, $ht
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($x, $y, 0, 0, (New-Object System.Drawing.Size $w, $ht)); $g.Dispose(); $bmp
}
# Bitmap of the whole outer window drawn by PrintWindow (works when the window is covered).
function Get-PrintedWindowBitmap($h) {
  $r = Get-WinRect $h; $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc(); [void][NP]::PrintWindow([IntPtr]$h, $hdc, 2); $g.ReleaseHdc($hdc); $g.Dispose()
  $bmp
}
# Saves a capture as a PNG (creating the folder) and disposes it.
function Save-CaptureBitmap($bmp, [string]$path) {
  New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null; $bmp.Save($path); $bmp.Dispose()
}
# Bitmap of a client sub-rectangle: a screen copy when nothing foreign covers it, else a PrintWindow crop.
function Get-ClientBitmap($h, $x, $y, $w, $ht) {
  $c = Get-Client $h
  if (Region-Is-Ours $h ($c.L + $x) ($c.T + $y) $w $ht) { return (Get-ScreenBitmap ($c.L + $x) ($c.T + $y) $w $ht) }
  $r = Get-WinRect $h; $full = Get-PrintedWindowBitmap $h
  $bmp = New-Object System.Drawing.Bitmap $w, $ht
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.DrawImage($full, (New-Object System.Drawing.Rectangle 0, 0, $w, $ht), (New-Object System.Drawing.Rectangle ($c.L - $r.L + $x), ($c.T - $r.T + $y), $w, $ht), [System.Drawing.GraphicsUnit]::Pixel)
  $g.Dispose(); $full.Dispose(); $bmp
}
# Input safety: keys go only to a foreground window of the player, clicks only to a point covered by it, so a
# stolen focus never sends input to another application.
function Foreground-Is-Ours { $f = [NI]::GetForegroundWindow(); $p = [uint32]0; [void][NO]::GetWindowThreadProcessId($f, [ref]$p); $p -eq $script:OwnerPid }
function Point-Is-Ours($h, $x, $y) { $c = Get-Client $h; [NO]::Owned([int]($c.L + $x), [int]($c.T + $y), $script:OwnerPid) }
function Get-WinRect($h) { $r = New-Object NI+RECT; [void][NI]::GetWindowRect([IntPtr]$h, [ref]$r); $r }
# Client area in screen pixels (left, top, width, height).
function Get-Client($h) {
  $c = New-Object NI+RECT; [void][NI]::GetClientRect([IntPtr]$h, [ref]$c)
  $p = New-Object NI+POINT; [void][NI]::ClientToScreen([IntPtr]$h, [ref]$p)
  [pscustomobject]@{ L = $p.X; T = $p.Y; W = $c.R - $c.L; H = $c.B - $c.T }
}
function Move-Mouse($x, $y) { [NI]::Move([int]$x, [int]$y) }
# Move to client coordinates (in physical pixels) of the window.
function Move-Client($h, $x, $y) { $c = Get-Client $h; [NI]::Move([int]($c.L + $x), [int]($c.T + $y)) }
function Wiggle($h, $x = 300, $y = 300) {
  Move-Client $h $x $y; Start-Sleep -Milliseconds 30
  Move-Client $h ($x + 37) ($y + 11); Start-Sleep -Milliseconds 30
  Move-Client $h ($x + 90) ($y + 25)
}
function Click-ClientButton($h, $x, $y, [bool]$right) {
  $name = if ($right) { "right click" } else { "click" }
  if (-not (Point-Is-Ours $h $x $y)) { Write-Host "WARN: $name skipped, the player is covered there"; return }
  Move-Client $h $x $y; Start-Sleep -Milliseconds 60
  if ($right) { [NI]::RightButton($true); Start-Sleep -Milliseconds 40; [NI]::RightButton($false) }
  else { [NI]::Button($true); Start-Sleep -Milliseconds 40; [NI]::Button($false) }
}
function Click-Client($h, $x, $y) { Click-ClientButton $h $x $y $false }
function RightClick-Client($h, $x, $y) { Click-ClientButton $h $x $y $true }
function Drag-Client($h, $x0, $y0, $x1, $y1, [int]$steps = 12) {
  if (-not (Point-Is-Ours $h $x0 $y0)) { Write-Host "WARN: drag skipped, the player is covered there"; return }
  Move-Client $h $x0 $y0; Start-Sleep -Milliseconds 80; [NI]::Button($true); Start-Sleep -Milliseconds 60
  foreach ($i in 1..$steps) { Move-Client $h ($x0 + ($x1 - $x0) * $i / $steps) ($y0 + ($y1 - $y0) * $i / $steps); Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 80; [NI]::Button($false)
}
function Wheel($delta) { [NI]::Wheel([int]$delta) }
function Press($vk) { if (-not (Foreground-Is-Ours)) { Write-Host "WARN: key skipped, the player is not foreground"; return }; [NI]::KeyEvent([uint16]$vk, $true); [NI]::KeyEvent([uint16]$vk, $false); Start-Sleep -Milliseconds 90 }
function Press-With($mod, $vk) {
  if (-not (Foreground-Is-Ours)) { Write-Host "WARN: key skipped, the player is not foreground"; return }
  [NI]::KeyEvent([uint16]$mod, $true); Start-Sleep -Milliseconds 30
  [NI]::KeyEvent([uint16]$vk, $true); [NI]::KeyEvent([uint16]$vk, $false); Start-Sleep -Milliseconds 30
  [NI]::KeyEvent([uint16]$mod, $false); Start-Sleep -Milliseconds 90
}
# Opens the Subtitles submenu of the player's context menu (right click, Down, Down, Right) and waits $SettleMs.
function Open-SubtitleMenu($Hwnd, [int]$SettleMs = 300) {
  RightClick-Client $Hwnd 700 500; Start-Sleep -Milliseconds 500
  Press 0x28; Press 0x28; Press 0x27; Start-Sleep -Milliseconds $SettleMs
}
# Types $Path into the file picker the player opened and confirms it, but only while the player owns the foreground.
function Submit-FilePickerPath([string]$Path, [int]$TypeDelayMs = 300) {
  if (Foreground-Is-Ours) {
    [System.Windows.Forms.SendKeys]::SendWait($Path.Replace("(", "{(}").Replace(")", "{)}")); Start-Sleep -Milliseconds $TypeDelayMs
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
  } else { Write-Host "WARN: dialog is not foreground, typing skipped" }
}
function Letter($c) { Press ([int][char]$c.ToString().ToUpper()) }

# Captures the client area of the window to a PNG (physical pixels).
function Shot($h, $path) {
  $c = Get-Client $h; Save-CaptureBitmap (Get-ClientBitmap $h 0 0 $c.W $c.H) $path
}
# Captures the whole outer window (title bar included).
function Shot-Window($h, $path) {
  $r = Get-WinRect $h
  Save-CaptureBitmap (Get-ScreenBitmap $r.L $r.T ($r.R - $r.L) ($r.B - $r.T)) $path
}
# Counts near-white pixels of a client sub-rectangle (x, y, w, h in physical client pixels): the controls draw white glyphs.
function White-Count($h, $x, $y, $w, $ht) {
  $bmp = Get-ClientBitmap $h $x $y $w $ht
  $n = 0
  for ($yy = 0; $yy -lt $ht; $yy += 2) { for ($xx = 0; $xx -lt $w; $xx += 2) { $px = $bmp.GetPixel($xx, $yy); if ($px.R -gt 225 -and $px.G -gt 225 -and $px.B -gt 225) { $n++ } } }
  $bmp.Dispose(); $n
}
# True when the control bar is drawn: white glyph/slider pixels inside the bar's own rect (DPI-aware, see Bar-Geom).
function Bar-Visible($h) {
  $g = Bar-Geom $h
  (White-Count $h $g.BarX $g.BarY $g.BarW $g.BarH) -gt 40
}

# Reads live client-pixel bounds for a UIA element on the bar, or $null when absent.
function Get-BarUiaRect($h, [string]$AutomationId) {
  try {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$h)
    if (-not $root) { return $null }
    $cond = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::AutomationIdProperty), $AutomationId
    $el = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
    if (-not $el) { return $null }
    $r = $el.Current.BoundingRectangle
    if ([double]::IsInfinity($r.Width) -or $r.Width -le 0 -or $r.Height -le 0) { return $null }
    $c = Get-Client $h
    $x0 = [int][Math]::Round($r.Left - $c.L)
    $y0 = [int][Math]::Round($r.Top - $c.T)
    $x1 = [int][Math]::Round($r.Right - $c.L)
    $y1 = [int][Math]::Round($r.Bottom - $c.T)
    [pscustomobject]@{
      X0 = $x0; Y0 = $y0; X1 = $x1; Y1 = $y1
      Cx = [int](($x0 + $x1) / 2); Cy = [int](($y0 + $y1) / 2)
      Offscreen = [bool]$el.Current.IsOffscreen
    }
  } catch { $null }
}

# Single-row bottom bar geometry in client pixels, mirroring shared/theme/theme.toml and bottom_bar.rs (dip x scale).
function Bar-Geom($h, [double]$Scale = 0) {
  $c = Get-Client $h
  $s = if ($Scale -gt 0) { $Scale } else { [NI]::GetDpiForWindow([IntPtr]$h) / 96.0 }
  $wd = $c.W / $s; $hd = $c.H / $s
  $bw = [Math]::Min(960.0, [Math]::Max(0.0, $wd - 32.0))
  $bx = ($wd - $bw) / 2.0; $by = $hd - 76.0
  $cy = $by + 30.0
  $uiaX = { param($id, $fallback) $u = Get-BarUiaRect $h $id; if ($u) { $u.Cx } else { [int]($fallback * $s) } }
  $seekUia = Get-BarUiaRect $h "Seek"
  if (-not $seekUia -or $seekUia.X1 -le $seekUia.X0) {
    throw "Seek bounds unavailable from UI Automation at client width $($c.W) px"
  }
  $muteUia = Get-BarUiaRect $h "Mute"
  $muteX = if ($muteUia) { $muteUia.Cx } else { [int](($bx + 154.0) * $s) }
  $volUia = Get-BarUiaRect $h "Volume"
  if ($volUia -and -not $volUia.Offscreen -and ($volUia.X1 - $volUia.X0) -ge 8) {
    $volX0 = $volUia.X0; $volX1 = $volUia.X1
  } else {
    $muteRight = if ($muteUia) { $muteUia.X1 } else { $muteX + [int](18.0 * $s) }
    $volX0 = $muteRight + [int](4.0 * $s); $volX1 = $volX0 + [int](64.0 * $s)
  }
  [pscustomobject]@{
    S = $s
    BarX = [int]($bx * $s); BarY = [int]($by * $s); BarW = [int]($bw * $s); BarH = [int](60.0 * $s)
    SeekCy = $seekUia.Cy; Cy = [int]($cy * $s)
    SeekX0 = $seekUia.X0; SeekX1 = $seekUia.X1
    Previous = (& $uiaX "Previous" ($bx + 30.0))
    Play = (& $uiaX "PlayPause" ($bx + 70.0))
    Next = (& $uiaX "Next" ($bx + 110.0))
    Mute = $muteX
    VolX0 = $volX0; VolX1 = $volX1
    Subs = (& $uiaX "Subtitles" ($bx + $bw - 144.0))
    Settings = (& $uiaX "Settings" ($bx + $bw - 106.0))
    Pip = (& $uiaX "Pip" ($bx + $bw - 68.0))
    Full = (& $uiaX "Fullscreen" ($bx + $bw - 30.0))
  }
}
# Saves a crop (client coordinates, physical px) of the window.
function Shot-Crop($h, $x, $y, $w, $ht, $path) {
  Save-CaptureBitmap (Get-ClientBitmap $h $x $y $w $ht) $path
}
function Shot-Bar($h, $path) { $g = Bar-Geom $h; $c = Get-Client $h; Shot-Crop $h ($g.BarX - 20) ($g.BarY - 300) ($g.BarW + 40) 420 $path }

# Captures the whole window with PrintWindow (works when covered; popup menus are not part of it).
function Print-Window($h, $path) {
  Save-CaptureBitmap (Get-PrintedWindowBitmap $h) $path
}
