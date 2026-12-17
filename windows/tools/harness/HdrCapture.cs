// HdrCapture: helper for check-sdr-white.ps1 (measures how bright SDR content looks with Windows HDR on).
//   HdrCapture white                      -> prints "SDRWHITE_NITS=<n>" (Windows "SDR content brightness", nits = level/1000*80)
//   HdrCapture ref x y w h seconds        -> shows a borderless topmost window with four gray bars (sRGB 255/191/128/64), a plain SDR window
//   HdrCapture place pid x y w h          -> moves + raises (topmost) the main window of process pid, prints its client rect "x y w h"
//   HdrCapture client pid                 -> prints the client rect of the main window of pid in physical screen pixels
//   HdrCapture hidecursor                 -> moves the mouse cursor to the bottom-right corner of the primary screen
//   HdrCapture capture out.png sx,sy,sw,sh x,y,w,h [x,y,w,h ...]
//        Desktop Duplication (DuplicateOutput1, R16G16B16A16_FLOAT scRGB, 1.0 = 80 nits). For every rect prints the mean R G B
//        and luminance in nits. Saves an 8-bit PNG of the save region sx,sy,sw,sh (SDR white level -> 255, sRGB encoded, clipped).
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Windows.Forms;

static class HdrCapture {
  // ---------------- display config (SDR white level) ----------------
  [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint f, out uint np, out uint nm);
  [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint f, ref uint np, IntPtr paths, ref uint nm, IntPtr modes, IntPtr topo);
  [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(IntPtr hdr);
  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int x, y; }

  static double SdrWhiteNits() {
    uint np, nm;
    if (GetDisplayConfigBufferSizes(2, out np, out nm) != 0) return -1;
    IntPtr paths = Marshal.AllocHGlobal((int)np * 72), modes = Marshal.AllocHGlobal((int)nm * 64 + 8);
    if (QueryDisplayConfig(2, ref np, paths, ref nm, modes, IntPtr.Zero) != 0) return -1;
    for (int i = 0; i < np; i++) {
      IntPtr p = paths + i * 72;
      IntPtr b = Marshal.AllocHGlobal(24);
      for (int k = 0; k < 24; k++) Marshal.WriteByte(b, k, 0);
      Marshal.WriteInt32(b, 0, 11); Marshal.WriteInt32(b, 4, 24);
      Marshal.WriteInt64(b, 8, Marshal.ReadInt64(p, 20));
      Marshal.WriteInt32(b, 16, Marshal.ReadInt32(p, 28));
      int rc = DisplayConfigGetDeviceInfo(b);
      int lvl = Marshal.ReadInt32(b, 20);
      Marshal.FreeHGlobal(b);
      if (rc == 0) return lvl / 1000.0 * 80.0;
    }
    return -1;
  }

  // ---------------- raw COM via vtables ----------------
  [DllImport("dxgi.dll")] static extern int CreateDXGIFactory1(ref Guid riid, out IntPtr f);
  [DllImport("d3d11.dll")] static extern int D3D11CreateDevice(IntPtr adapter, int driverType, IntPtr sw, uint flags, IntPtr levels, uint nlevels,
    uint sdk, out IntPtr dev, out int level, out IntPtr ctx);
  [DllImport("ole32.dll")] static extern int CoInitializeEx(IntPtr r, uint f);

  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_P(IntPtr self, IntPtr a);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_UP(IntPtr self, uint a, out IntPtr b);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_QI(IntPtr self, ref Guid g, out IntPtr o);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Out(IntPtr self, out IntPtr o);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Dup1(IntPtr self, IntPtr dev, uint flags, uint n, IntPtr fmts, out IntPtr dup);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Out2(IntPtr self, IntPtr dev, out IntPtr o);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Acq(IntPtr self, uint timeout, IntPtr info, out IntPtr res);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Rel(IntPtr self);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Tex(IntPtr self, IntPtr desc, IntPtr init, out IntPtr tex);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate void D_GetDesc(IntPtr self, IntPtr desc);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate void D_Copy(IntPtr self, IntPtr dst, IntPtr src);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate int D_Map(IntPtr self, IntPtr res, uint sub, uint type, uint flags, IntPtr mapped);
  [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate void D_Unmap(IntPtr self, IntPtr res, uint sub);

  static T V<T>(IntPtr obj, int idx) where T : class {
    IntPtr vt = Marshal.ReadIntPtr(obj);
    return Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(vt, idx * IntPtr.Size), typeof(T)) as T;
  }
  static void Release(IntPtr o) { if (o != IntPtr.Zero) V<D_Rel>(o, 2)(o); }
  static IntPtr QI(IntPtr o, string iid) { Guid g = new Guid(iid); IntPtr r; int hr = V<D_QI>(o, 0)(o, ref g, out r); if (hr != 0) throw new Exception("QI " + iid + " hr=0x" + hr.ToString("X")); return r; }
  static void Hr(int hr, string what) { if (hr != 0) throw new Exception(what + " failed hr=0x" + hr.ToString("X8")); }

  static double Half(ushort h) {
    int s = (h >> 15) & 1, e = (h >> 10) & 31, m = h & 1023;
    double v = e == 0 ? m / 1024.0 * Math.Pow(2, -14) : e == 31 ? 65504 : (1 + m / 1024.0) * Math.Pow(2, e - 15);
    return s == 1 ? -v : v;
  }

  static int Capture(string[] a) {
    string outPng = a[1];
    int[] save = ParseRect(a[2]);
    int n = a.Length - 3;
    int[][] rects = new int[n][];
    for (int i = 0; i < n; i++) rects[i] = ParseRect(a[3 + i]);
    double white = SdrWhiteNits();

    Guid fid = new Guid("770aae78-f26f-4dba-a829-253c83d1b387");
    IntPtr fac; Hr(CreateDXGIFactory1(ref fid, out fac), "CreateDXGIFactory1");
    IntPtr adapter = IntPtr.Zero, output = IntPtr.Zero;
    int cx = save[0] + save[2] / 2, cy = save[1] + save[3] / 2;
    for (uint ai = 0; ; ai++) {
      IntPtr ad; if (V<D_UP>(fac, 7)(fac, ai, out ad) != 0) break;
      for (uint oi = 0; ; oi++) {
        IntPtr o; if (V<D_UP>(ad, 7)(ad, oi, out o) != 0) break;
        IntPtr desc = Marshal.AllocHGlobal(100);
        V<D_P>(o, 7)(o, desc);
        int l = Marshal.ReadInt32(desc, 64), t = Marshal.ReadInt32(desc, 68), r = Marshal.ReadInt32(desc, 72), b = Marshal.ReadInt32(desc, 76);
        Marshal.FreeHGlobal(desc);
        if (cx >= l && cx < r && cy >= t && cy < b) {
          adapter = ad; output = o;
          Console.WriteLine("output desktop rect {0},{1} - {2},{3}", l, t, r, b);
          OutL = l; OutT = t;
          break;
        }
        Release(o);
      }
      if (output != IntPtr.Zero) break;
      Release(ad);
    }
    if (output == IntPtr.Zero) throw new Exception("no output contains the save region");

    IntPtr dev, ctx; int lvl;
    Hr(D3D11CreateDevice(adapter, 0, IntPtr.Zero, 0x20, IntPtr.Zero, 0, 7, out dev, out lvl, out ctx), "D3D11CreateDevice");
    IntPtr out5 = QI(output, "80A07424-AB52-42EB-833C-0C42FD282D98");
    IntPtr fmts = Marshal.AllocHGlobal(8);
    Marshal.WriteInt32(fmts, 0, 10);  // DXGI_FORMAT_R16G16B16A16_FLOAT
    Marshal.WriteInt32(fmts, 4, 87);  // DXGI_FORMAT_B8G8R8A8_UNORM (SDR fallback)
    IntPtr dup;
    int dhr = V<D_Dup1>(out5, 26)(out5, dev, 0, 1, fmts, out dup);   // fp16 only (HDR on)
    if (dhr != 0) {
      Console.WriteLine("DuplicateOutput1 (fp16) hr=0x{0:X8}, retrying fp16+rgb10a2", dhr);
      Marshal.WriteInt32(fmts, 4, 24);   // R10G10B10A2_UNORM
      dhr = V<D_Dup1>(out5, 26)(out5, dev, 0, 2, fmts, out dup);
      Marshal.WriteInt32(fmts, 4, 87);
    }
    if (dhr != 0) {   // SDR desktop: fp16 is not offered; retry with the 8-bit format only
      Console.WriteLine("DuplicateOutput1 (fp16) hr=0x{0:X8}, retrying bgra8 only", dhr);
      dhr = V<D_Dup1>(out5, 26)(out5, dev, 0, 1, fmts + 4, out dup);
    }
    if (dhr != 0) {   // plain DuplicateOutput (IDXGIOutput1, always BGRA8)
      IntPtr out1 = QI(output, "00cddea8-939b-4b83-a340-a685226666cc");
      dhr = V<D_Out2>(out1, 22)(out1, dev, out dup);
    }
    Hr(dhr, "DuplicateOutput1");

    IntPtr info = Marshal.AllocHGlobal(64), res = IntPtr.Zero;
    int hr = -1;
    for (int tries = 0; tries < 40; tries++) {
      hr = V<D_Acq>(dup, 8)(dup, 500, info, out res);
      if (hr == 0 && Marshal.ReadInt32(info, 16) > 0) break;   // AccumulatedFrames > 0
      if (hr == 0) { V<D_Rel>(dup, 14)(dup); Release(res); res = IntPtr.Zero; }
    }
    Hr(hr, "AcquireNextFrame");
    IntPtr tex = QI(res, "6f15aaf2-d208-4e89-9ab4-489535d34f9c");
    IntPtr desc2 = Marshal.AllocHGlobal(44);
    V<D_GetDesc>(tex, 10)(tex, desc2);
    int W = Marshal.ReadInt32(desc2, 0), H = Marshal.ReadInt32(desc2, 4), fmt = Marshal.ReadInt32(desc2, 16);
    Console.WriteLine("captured texture {0}x{1} DXGI_FORMAT={2}", W, H, fmt);
    Marshal.WriteInt32(desc2, 28, 3);        // USAGE_STAGING
    Marshal.WriteInt32(desc2, 32, 0);        // bind flags
    Marshal.WriteInt32(desc2, 36, 0x20000);  // CPU read
    Marshal.WriteInt32(desc2, 40, 0);
    IntPtr stg; Hr(V<D_Tex>(dev, 5)(dev, desc2, IntPtr.Zero, out stg), "CreateTexture2D");
    V<D_Copy>(ctx, 47)(ctx, stg, tex);
    IntPtr mapped = Marshal.AllocHGlobal(24);
    Hr(V<D_Map>(ctx, 14)(ctx, stg, 0, 1, 0, mapped), "Map");
    IntPtr data = Marshal.ReadIntPtr(mapped, 0); int pitch = Marshal.ReadInt32(mapped, 8);
    bool fp16 = fmt == 10;
    if (!fp16 && fmt != 87) throw new Exception("unexpected format " + fmt);

    Func<int, int, double[]> px = delegate(int x, int y) {   // x,y relative to output; returns scRGB linear (1.0 = 80 nits)
      double[] c = new double[3];
      if (x < 0 || y < 0 || x >= W || y >= H) return c;
      if (fp16) {
        IntPtr p = data + y * pitch + x * 8;
        c[0] = Half((ushort)Marshal.ReadInt16(p, 0)); c[1] = Half((ushort)Marshal.ReadInt16(p, 2)); c[2] = Half((ushort)Marshal.ReadInt16(p, 4));
      } else {
        IntPtr p = data + y * pitch + x * 4;
        for (int k = 0; k < 3; k++) { double s = Marshal.ReadByte(p, 2 - k) / 255.0; c[k] = s <= 0.04045 ? s / 12.92 : Math.Pow((s + 0.055) / 1.055, 2.4); }
      }
      return c;
    };

    Console.WriteLine("SDRWHITE_NITS={0:F1}", white);
    for (int i = 0; i < n; i++) {
      double[] sum = new double[3]; int cnt = 0;
      for (int y = rects[i][1]; y < rects[i][1] + rects[i][3]; y++)
        for (int x = rects[i][0]; x < rects[i][0] + rects[i][2]; x++) { double[] c = px(x - OutL, y - OutT); sum[0] += c[0]; sum[1] += c[1]; sum[2] += c[2]; cnt++; }
      double r = sum[0] / cnt * 80, g = sum[1] / cnt * 80, b = sum[2] / cnt * 80;
      Console.WriteLine("RECT {0} R={1:F1} G={2:F1} B={3:F1} Y={4:F2}", i, r, g, b, 0.2126 * r + 0.7152 * g + 0.0722 * b);
    }

    // PNG preview of the save region: SDR white level (or 80 nits in SDR mode) -> 255
    double scale = fp16 && white > 0 ? 80.0 / white : 1.0;
    using (Bitmap bmp = new Bitmap(save[2], save[3], PixelFormat.Format24bppRgb)) {
      for (int y = 0; y < save[3]; y++)
        for (int x = 0; x < save[2]; x++) {
          double[] c = px(save[0] + x - OutL, save[1] + y - OutT);
          int[] v = new int[3];
          for (int k = 0; k < 3; k++) {
            double l = Math.Max(0, Math.Min(1, c[k] * scale));
            double s = l <= 0.0031308 ? l * 12.92 : 1.055 * Math.Pow(l, 1 / 2.4) - 0.055;
            v[k] = (int)Math.Round(s * 255);
          }
          bmp.SetPixel(x, y, Color.FromArgb(v[0], v[1], v[2]));
        }
      bmp.Save(outPng, ImageFormat.Png);
    }
    Console.WriteLine("saved " + outPng);
    V<D_Unmap>(ctx, 15)(ctx, stg, 0);
    V<D_Rel>(dup, 14)(dup);
    return 0;
  }
  static int OutL, OutT;

  static int[] ParseRect(string s) {
    string[] p = s.Split(',');
    return new int[] { int.Parse(p[0], CultureInfo.InvariantCulture), int.Parse(p[1], CultureInfo.InvariantCulture), int.Parse(p[2], CultureInfo.InvariantCulture), int.Parse(p[3], CultureInfo.InvariantCulture) };
  }

  static string ClientRect(IntPtr h) {
    RECT r; GetClientRect(h, out r);
    POINT p = new POINT(); ClientToScreen(h, ref p);
    return string.Format("{0} {1} {2} {3}", p.x, p.y, r.r - r.l, r.b - r.t);
  }

  static IntPtr MainWnd(string pid) {
    Process p = Process.GetProcessById(int.Parse(pid));
    for (int i = 0; i < 50 && p.MainWindowHandle == IntPtr.Zero; i++) { System.Threading.Thread.Sleep(100); p.Refresh(); }
    return p.MainWindowHandle;
  }

  class RefForm : Form {
    protected override void OnPaint(PaintEventArgs e) {
      int[] lv = { 255, 191, 128, 64 };
      int w = ClientSize.Width / 4;
      for (int i = 0; i < 4; i++) using (Brush b = new SolidBrush(Color.FromArgb(lv[i], lv[i], lv[i]))) e.Graphics.FillRectangle(b, i * w, 0, i == 3 ? ClientSize.Width - 3 * w : w, ClientSize.Height);
    }
  }

  [STAThread]
  static int Main(string[] a) {
    SetProcessDpiAwarenessContext(new IntPtr(-4));
    try {
      switch (a.Length > 0 ? a[0] : "") {
        case "white": Console.WriteLine("SDRWHITE_NITS={0:F1}", SdrWhiteNits()); return 0;
        case "client": Console.WriteLine(ClientRect(MainWnd(a[1]))); return 0;
        case "hidecursor": SetCursorPos(GetSystemMetrics(0) - 1, GetSystemMetrics(1) - 1); return 0;
        case "place": {
          IntPtr h = MainWnd(a[1]);
          SetWindowPos(h, new IntPtr(-1), int.Parse(a[2]), int.Parse(a[3]), int.Parse(a[4]), int.Parse(a[5]), 0x0040);
          SetForegroundWindow(h);
          System.Threading.Thread.Sleep(500);
          Console.WriteLine(ClientRect(h));
          return 0;
        }
        case "ref": {
          RefForm f = new RefForm();
          f.FormBorderStyle = FormBorderStyle.None; f.StartPosition = FormStartPosition.Manual; f.TopMost = true; f.ShowInTaskbar = false;
          f.Bounds = new Rectangle(int.Parse(a[1]), int.Parse(a[2]), int.Parse(a[3]), int.Parse(a[4]));
          Timer t = new Timer(); t.Interval = int.Parse(a[5]) * 1000; t.Tick += delegate { f.Close(); }; t.Start();
          Application.Run(f);
          return 0;
        }
        case "capture": return Capture(a);
      }
      Console.Error.WriteLine("usage: see header"); return 2;
    } catch (Exception e) { Console.WriteLine("ERROR " + e.Message); return 1; }
  }
}
