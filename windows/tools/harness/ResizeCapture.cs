// Live-resize flicker detector. Drives a resize of one window (real mouse drag on the bottom-right corner via
// SendInput, or a SetWindowPos loop) while a second thread copies ONLY that window's rect from the screen at
// high rate and measures every frame. A frame is copied only while every sampled point of the window rect
// belongs to the window's own process (WindowFromPoint), so no other application can end up in a capture.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ResizeCapture {
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx, dy, mouseData; public uint dwFlags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct U { [FieldOffset(0)] public MOUSEINPUT mi; }
  [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public U u; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(long pt);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);
  [DllImport("winmm.dll")] static extern uint timeEndPeriod(uint ms);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attr, out RECT r, int size);
  [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, uint rop);
  [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr dc, ref BITMAPINFOHEADER bi, uint usage, out IntPtr bits, IntPtr sect, uint off);
  [StructLayout(LayoutKind.Sequential)] struct BITMAPINFOHEADER { public uint size; public int w, h; public ushort planes, bpp; public uint comp, sizeImage; public int xpm, ypm; public uint used, important; }

  static void Mouse(int px, int py, uint flags) {
    int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
    var i = new INPUT[1]; i[0].type = 0;
    i[0].u.mi.dx = (int)Math.Round(px * 65535.0 / (w - 1)); i[0].u.mi.dy = (int)Math.Round(py * 65535.0 / (h - 1));
    i[0].u.mi.dwFlags = flags | 0x8000 | (flags == 0 ? 0x0001u : 0);
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  static void Btn(bool down) { var i = new INPUT[1]; i[0].u.mi.dwFlags = down ? 0x0002u : 0x0004u; SendInput(1, i, Marshal.SizeOf(typeof(INPUT))); }

  static bool Ours(IntPtr hwnd, uint pid, RECT r) {
    int w = r.R - r.L, h = r.B - r.T;
    foreach (double fy in new[] { 0.03, 0.5, 0.97 }) foreach (double fx in new[] { 0.03, 0.5, 0.97 }) {
      IntPtr o = WindowFromPoint(((long)(r.T + (int)(h * fy)) << 32) | (uint)(r.L + (int)(w * fx)));
      if (o == IntPtr.Zero) return false; uint p; GetWindowThreadProcessId(o, out p); if (p != pid) return false;
    }
    return true;
  }

  class Frame { public double T; public int CW, CH, WW, WH; public double WhiteFrac, BlackFrac, EdgeErr; public int L = -1, Rr = -1, Tt = -1, Bb = -1, ExpL, ExpR, ExpT, ExpB; public bool Flag; public string Why = ""; public Bitmap Img; }

  // mode: "drag" or "setpos". videoW/H = 0 when no video is shown (empty state). Returns a one-line summary.
  public static string Run(IntPtr hwnd, uint pid, string mode, int durationMs, int videoW, int videoH, string outDir, string tag) {
    Directory.CreateDirectory(outDir);
    var frames = new List<Frame>(); var sw = Stopwatch.StartNew(); volatile_stop = false;
    int skipped = 0, unstable = 0, moving = 0, grabs = 0, kept = 0; uint dpi = GetDpiForWindow(hwnd);
    IntPtr screen = GetDC(IntPtr.Zero), memdc = CreateCompatibleDC(screen), dib = IntPtr.Zero, dibBits = IntPtr.Zero; int dibW = 0, dibH = 0; byte[] buf = null; double blitMs = 0;
    var cap = new Thread(() => {
      while (!volatile_stop) {
        RECT r1, c1; POINT p1 = new POINT();
        if (IsIconic(hwnd) || !GetClientRect(hwnd, out c1) || !ClientToScreen(hwnd, ref p1)) { Thread.Sleep(2); continue; }
        // Only the client area is copied (the frame's invisible border and shadow can show other applications).
        r1.L = p1.X; r1.T = p1.Y; r1.R = p1.X + c1.R; r1.B = p1.Y + c1.B;
        int ww = r1.R - r1.L, wh = r1.B - r1.T; if (ww <= 0 || wh <= 0) continue;
        if (!Ours(hwnd, pid, r1)) { skipped++; Thread.Sleep(2); continue; }
        if (dib == IntPtr.Zero || ww != dibW || wh != dibH) {
          if (dib != IntPtr.Zero) DeleteObject(dib);
          var bi = new BITMAPINFOHEADER { size = 40, w = ww, h = -wh, planes = 1, bpp = 32 };
          dib = CreateDIBSection(memdc, ref bi, 0, out dibBits, IntPtr.Zero, 0); dibW = ww; dibH = wh; SelectObject(memdc, dib);
          buf = new byte[ww * wh * 4];
        }
        var tb = sw.Elapsed.TotalMilliseconds;
        BitBlt(memdc, 0, 0, ww, wh, screen, r1.L, r1.T, 0x00CC0020 | 0x40000000);
        double t = sw.Elapsed.TotalMilliseconds; grabs++; blitMs += t - tb;
        RECT c; GetClientRect(hwnd, out c); var po = new POINT(); ClientToScreen(hwnd, ref po);
        if (po.X != p1.X || po.Y != p1.Y) { unstable++; continue; }
        if (c.R != c1.R || c.B != c1.B) moving++;
        Marshal.Copy(dibBits, buf, 0, buf.Length);
        var f = Analyse(buf, ww, wh, 0, 0, c1.R - c1.L, c1.B - c1.T, c.R - c.L, c.B - c.T, videoW, videoH); f.T = t; f.WW = ww; f.WH = wh;
        bool keep = grabs % 2 == 0 || f.WhiteFrac > 0.20 || (f.BlackFrac > 0.995 && videoW > 0) || (videoW > 0 && f.EdgeErr > 8);
        // pixels are saved only when the client size did not change during the copy (so no pixel outside our window)
        if (keep && kept < 90 && c.R == c1.R && c.B == c1.B) { kept++; f.Img = ToBitmap(buf, ww, wh); }
        lock (frames) frames.Add(f);
      }
    });
    cap.IsBackground = true; timeBeginPeriod(1);
    string drive = "";
    try {
      RECT w0; GetWindowRect(hwnd, out w0);
      RECT vis; if (DwmGetWindowAttribute(hwnd, 9, out vis, 16) != 0) vis = w0;
      int sx = w0.R - 4, sy = w0.B - 4; int baseW = w0.R - w0.L, baseH = w0.B - w0.T;
      if (mode == "drag") {
        long pt = ((long)sy << 32) | (uint)sx; IntPtr under = WindowFromPoint(pt); uint pp; GetWindowThreadProcessId(under, out pp);
        long hit = (long)SendMessage(hwnd, 0x84, IntPtr.Zero, (IntPtr)((sy << 16) | (sx & 0xFFFF)));
        drive = "grab=(" + sx + "," + sy + ") nchittest=" + hit + " ours=" + (pp == pid);
        if (pp != pid || hit != 17) return "ABORT: bottom-right corner is not a resize border of our window (" + drive + ")";
        Mouse(sx, sy, 0); Thread.Sleep(150); Btn(true); Thread.Sleep(80);
      }
      cap.Start(); sw.Restart();
      int maxdx = Math.Min(480, GetSystemMetrics(0) - 60 - w0.R), maxdy = Math.Min(260, GetSystemMetrics(1) - 100 - w0.B);
      while (sw.ElapsedMilliseconds < durationMs) {
        double ph = sw.Elapsed.TotalMilliseconds / 1500.0 * 2 * Math.PI;           // two full grow/shrink cycles in 3 s
        double kx = (1 - Math.Cos(ph)) / 2, ky = (1 - Math.Cos(ph * 1.0 + 0.8)) / 2;
        int dx = (int)(maxdx * kx), dy = (int)(maxdy * ky);
        if (mode == "drag") Mouse(sx + dx, sy + dy, 0);
        else SetWindowPos(hwnd, IntPtr.Zero, w0.L, w0.T, baseW + dx, baseH + dy, 0x0004 | 0x0010);
        Thread.Sleep(14);
      }
      if (mode == "drag") { Mouse(sx, sy, 0); Thread.Sleep(120); }
    } finally {
      if (mode == "drag") Btn(false);
      Thread.Sleep(150); volatile_stop = true; if (cap.IsAlive) cap.Join(2000); timeEndPeriod(1);
    }
    DeleteDC(memdc); if (dib != IntPtr.Zero) DeleteObject(dib); ReleaseDC(IntPtr.Zero, screen);
    drive += " blit=" + (grabs > 0 ? blitMs / grabs : 0).ToString("F1") + "ms";
    return Report(frames, durationMs, skipped, unstable, moving, grabs, outDir, tag, drive, dpi);
  }
  static volatile bool volatile_stop;

  static Bitmap ToBitmap(byte[] buf, int w, int h) {
    var b = new Bitmap(w, h, PixelFormat.Format32bppRgb);
    var d = b.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format32bppRgb);
    Marshal.Copy(buf, 0, d.Scan0, buf.Length); b.UnlockBits(d); return b;
  }

  static void Expect(int cw, int ch, int vw, int vh, out int l, out int r, out int t, out int b) {
    double s = Math.Min((double)cw / vw, (double)ch / vh); double dw = vw * s, dh = vh * s;
    l = (int)Math.Round((cw - dw) / 2); r = (int)Math.Round((cw + dw) / 2) - 1; t = (int)Math.Round((ch - dh) / 2); b = (int)Math.Round((ch + dh) / 2) - 1;
  }
  static int Dist(int v, int a, int b) { int lo = Math.Min(a, b), hi = Math.Max(a, b); return v < lo ? lo - v : v > hi ? v - hi : 0; }

  // The window rect is read before and after the screen copy; the video edge may be anywhere between the
  // expected positions for the two client sizes (A before, B after). Only an edge outside that bracket is an error.
  static Frame Analyse(byte[] buf, int bw, int bh, int cx, int cy, int cwA, int chA, int cwB, int chB, int vw, int vh) {
    int cw = Math.Min(cwA, cwB), ch = Math.Min(chA, chB);
    var f = new Frame { CW = cwA, CH = chA }; int stride = bw * 4;
    var bmp = new { Width = bw, Height = bh };
    int n = 0, white = 0, black = 0, step = 2;
    // video edges: scan rows/cols in bands that avoid the control bar (bottom 18 % centre) and top strip
    int left = int.MaxValue, right = -1, top = int.MaxValue, bottom = -1;
    for (int y = 0; y < ch; y += step) {
      int py = cy + y; if (py < 0 || py >= bmp.Height) continue;
      for (int x = 0; x < cw; x += step) {
        int px = cx + x; if (px < 0 || px >= bmp.Width) continue;
        int o = py * stride + px * 4; int b = buf[o], g = buf[o + 1], r = buf[o + 2]; int mx = Math.Max(r, Math.Max(g, b));
        n++; if (mx >= 245 && Math.Min(r, Math.Min(g, b)) >= 245) white++; if (mx <= 20) black++;
        bool lit = mx > 28;
        bool inBar = y > ch * 0.80 && x > cw * 0.06 && x < cw * 0.94;
        if (lit && !inBar) {
          if (y > ch * 0.20 && y < ch * 0.75) { if (x < left) left = x; if (x > right) right = x; }
          if (x > cw * 0.45 && x < cw * 0.85) { if (y < top) top = y; if (y > bottom) bottom = y; }
        }
      }
    }
    f.WhiteFrac = n == 0 ? 0 : (double)white / n; f.BlackFrac = n == 0 ? 0 : (double)black / n;
    if (vw > 0) {
      int aL, aR, aT, aB, bL, bR, bT, bB; Expect(cwA, chA, vw, vh, out aL, out aR, out aT, out aB); Expect(cwB, chB, vw, vh, out bL, out bR, out bT, out bB);
      f.ExpL = aL; f.ExpR = aR; f.ExpT = aT; f.ExpB = aB;
      f.L = left == int.MaxValue ? -1 : left; f.Rr = right; f.Tt = top == int.MaxValue ? -1 : top; f.Bb = bottom;
      // only the edges that are inside the client (letterbox sides) count; a side touching the client edge is expected at 0 / cw-1
      double err = 0; bool wide = aL > 2 || bL > 2; bool tall = aT > 2 || bT > 2;
      if (f.L < 0) err = Math.Max(cw, ch);
      else {
        if (wide || !tall) err = Math.Max(err, Math.Max(Dist(f.L, aL, bL), Dist(f.Rr, aR, bR)));
        if (tall || !wide) { err = Math.Max(err, Dist(f.Tt, aT, bT)); if (Math.Max(aB, bB) < ch * 0.78) err = Math.Max(err, Dist(f.Bb, aB, bB)); }
      }
      f.EdgeErr = err;
    }
    return f;
  }

  static string Report(List<Frame> frames, int durationMs, int skipped, int unstable, int moving, int grabs, string outDir, string tag, string drive, uint dpi) {
    int tol = 8, consecutive = 0, worstRun = 0; int white = 0, blank = 0, edge = 0; double maxErr = 0, maxWhite = 0;
    // the stable-rect filter already dropped frames mid-change; skip the first 150 ms and last 150 ms (mouse press / release)
    var list = frames.FindAll(x => x.T > 100);
    foreach (var f in list) {
      var why = new StringBuilder();
      if (f.WhiteFrac > 0.20) { why.Append("white "); white++; }
      if (f.BlackFrac > 0.995 && f.ExpR > 0) { why.Append("all-black "); blank++; }
      bool bad = false;
      if (f.L >= -1 && f.EdgeErr > tol && f.ExpR > 0) bad = true;
      if (bad) { consecutive++; worstRun = Math.Max(worstRun, consecutive); if (consecutive > 2) { why.Append("edge-lag "); edge++; } } else consecutive = 0;
      maxErr = Math.Max(maxErr, f.EdgeErr); maxWhite = Math.Max(maxWhite, f.WhiteFrac);
      f.Flag = why.Length > 0; f.Why = why.ToString();
    }
    var sb = new StringBuilder();
    sb.AppendFormat("{0}: grabs={1} analysed={2} (~{3:F0} fps) skipped-not-ours={4} left-top-moved={5} resizing-during-copy={8} dpi={6} {7}\n", tag, grabs, list.Count, list.Count * 1000.0 / durationMs, skipped, unstable, dpi, drive, moving);
    sb.AppendFormat("  white-frames={0} all-black-frames={1} edge-lag-frames={2} worst-edge-run={3} max-edge-err={4:F0}px max-white={5:P0}\n", white, blank, edge, worstRun, maxErr, maxWhite);
    // csv
    var csv = new StringBuilder("t_ms,win_w,win_h,client_w,client_h,left,right,top,bottom,exp_left,exp_right,exp_top,exp_bottom,edge_err,white,black,flag\n");
    foreach (var f in list) csv.AppendFormat("{0:F1},{1},{2},{3},{4},{5},{6},{7},{8},{9},{10},{11},{12},{13:F0},{14:F3},{15:F3},{16}\n", f.T, f.WW, f.WH, f.CW, f.CH, f.L, f.Rr, f.Tt, f.Bb, f.ExpL, f.ExpR, f.ExpT, f.ExpB, f.EdgeErr, f.WhiteFrac, f.BlackFrac, f.Why.Trim());
    File.WriteAllText(Path.Combine(outDir, tag + ".csv"), csv.ToString());
    // representative frames: up to 4 flagged + 3 evenly spaced, and a contact sheet of 24 evenly spaced frames
    var withImg = list.FindAll(x => x.Img != null);
    var picks = new List<Frame>(); foreach (var f in withImg) if (f.Flag && picks.Count < 4) picks.Add(f);
    for (int k = 0; k < 3 && withImg.Count > 0; k++) { var c = withImg[(int)((k + 0.5) * withImg.Count / 3)]; if (!picks.Contains(c)) picks.Add(c); }
    int idx = 0; foreach (var f in picks) f.Img.Save(Path.Combine(outDir, tag + "-frame" + (idx++) + (f.Flag ? "-FLAG" : "") + ".png"), ImageFormat.Png);
    int cols = 6, rows = 4, tw = 320, th = 200; int cnt = Math.Min(cols * rows, withImg.Count);
    if (cnt > 0) using (var sheet = new Bitmap(cols * tw, rows * th)) using (var g = Graphics.FromImage(sheet)) {
      g.Clear(Color.FromArgb(40, 40, 40)); g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBilinear;
      for (int k = 0; k < cnt; k++) {
        var f = withImg[(int)((k + 0.5) * withImg.Count / cnt)]; double s = Math.Min((double)(tw - 4) / f.Img.Width, (double)(th - 4) / f.Img.Height);
        int w = (int)(f.Img.Width * s), h = (int)(f.Img.Height * s); int x = (k % cols) * tw + 2, y = (k / cols) * th + 2;
        g.DrawImage(f.Img, x, y, w, h); g.DrawRectangle(f.Flag ? Pens.Red : Pens.Gray, x, y, w, h);
      }
      sheet.Save(Path.Combine(outDir, tag + "-contact.png"), ImageFormat.Png);
    }
    foreach (var f in frames) if (f.Img != null) f.Img.Dispose();
    foreach (var f in list) if (f.Flag) sb.AppendFormat("  FLAG t={0:F0}ms win={1}x{2} client={3}x{4} edges L{5}/R{6}/T{7}/B{8} exp L{9}/R{10}/T{11}/B{12} white={13:P0} {14}\n", f.T, f.WW, f.WH, f.CW, f.CH, f.L, f.Rr, f.Tt, f.Bb, f.ExpL, f.ExpR, f.ExpT, f.ExpB, f.WhiteFrac, f.Why);
    return sb.ToString();
  }
}
