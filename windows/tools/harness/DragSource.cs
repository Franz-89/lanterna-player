// Test harness: starts a real OLE drag (CF_HDROP) from the mouse-down of its own form, driven by SendInput, and
// releases it over a screen point. Usage: DragSource.exe <file> <screenX> <screenY> [self]
//   self: also shows a second AllowDrop form at the target and reports what it received (proves the harness).
// Prints "RESULT drop-effect=<effect>" and, in self mode, "SELF received=<path>". Exit code 0 when the drag ran.
using System;
using System.Collections.Specialized;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

static class Native {
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy, mouseData; public uint dwFlags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] public struct U { [FieldOffset(0)] public MOUSEINPUT mi; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public U u; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  static void Send(int x, int y, uint flags) {
    var i = new INPUT[1]; i[0].type = 0;
    i[0].u.mi.dx = x; i[0].u.mi.dy = y; i[0].u.mi.dwFlags = flags;
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void MoveTo(int px, int py) {
    int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
    Send((int)Math.Round(px * 65535.0 / (w - 1)), (int)Math.Round(py * 65535.0 / (h - 1)), 0x0001 | 0x8000);
  }
  public static void Button(bool down) { Send(0, 0, down ? 0x0002u : 0x0004u); }
}

class SourceForm : Form {
  public string File; public int TX, TY; public DragDropEffects Effect = DragDropEffects.None; public bool Started;
  public SourceForm(string file, int tx, int ty) {
    File = file; TX = tx; TY = ty;
    Text = "drag-source-harness"; FormBorderStyle = FormBorderStyle.None; StartPosition = FormStartPosition.Manual;
    Location = new Point(40, 40); Size = new Size(160, 80); BackColor = Color.DarkSlateBlue; TopMost = true; ShowInTaskbar = false;
    MouseDown += (s, e) => {
      Started = true;
      var data = new DataObject();
      var list = new StringCollection(); list.Add(File); data.SetFileDropList(list);
      Effect = DoDragDrop(data, DragDropEffects.Copy | DragDropEffects.Move | DragDropEffects.Link);
      BeginInvoke((Action)(() => Close()));
    };
  }
}

class TargetForm : Form {
  public string Received;
  public TargetForm(int tx, int ty) {
    Text = "drop-target-harness"; FormBorderStyle = FormBorderStyle.None; StartPosition = FormStartPosition.Manual;
    Location = new Point(tx - 100, ty - 60); Size = new Size(200, 120); BackColor = Color.Maroon; TopMost = true; ShowInTaskbar = false;
    AllowDrop = true;
    DragEnter += (s, e) => { e.Effect = e.Data.GetDataPresent(DataFormats.FileDrop) ? DragDropEffects.Copy : DragDropEffects.None; };
    DragDrop += (s, e) => { var f = (string[])e.Data.GetData(DataFormats.FileDrop); Received = f[0]; };
  }
}

static class Program {
  [STAThread] static int Main(string[] a) {
    Native.SetProcessDPIAware();
    string file = a[0]; int tx = int.Parse(a[1]), ty = int.Parse(a[2]); bool self = a.Length > 3 && a[3] == "self";
    Application.EnableVisualStyles();
    TargetForm target = null;
    if (self) { target = new TargetForm(tx, ty); target.Show(); }
    var src = new SourceForm(file, tx, ty);
    var worker = new Thread(() => {
      Thread.Sleep(600);                                       // let the form paint
      Native.MoveTo(100, 80); Thread.Sleep(150);               // over the source form
      Native.Button(true); Thread.Sleep(120);                  // MouseDown -> DoDragDrop starts on the UI thread
      Native.MoveTo(106, 84); Thread.Sleep(80); Native.MoveTo(118, 96); Thread.Sleep(80);
      int x0 = 118, y0 = 96;
      for (int i = 1; i <= 30; i++) { Native.MoveTo(x0 + (tx - x0) * i / 30, y0 + (ty - y0) * i / 30); Thread.Sleep(25); }
      Thread.Sleep(400);                                       // hover so the target gets DragOver
      Native.MoveTo(tx, ty); Thread.Sleep(150);
      Native.Button(false);
    });
    worker.IsBackground = true;
    var watchdog = new System.Windows.Forms.Timer { Interval = 15000 };
    watchdog.Tick += (s, e) => { Console.WriteLine("RESULT timeout"); Environment.Exit(3); };
    watchdog.Start();
    src.Shown += (s, e) => worker.Start();
    Application.Run(src);
    Console.WriteLine("RESULT started=" + src.Started + " drop-effect=" + src.Effect);
    if (self) Console.WriteLine("SELF received=" + (target.Received ?? "<nothing>"));
    return src.Started ? 0 : 2;
  }
}
