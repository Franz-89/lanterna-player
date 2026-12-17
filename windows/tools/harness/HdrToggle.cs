// HdrToggle status|on|off: reads/sets Windows advanced color (HDR) on every active display target that supports it.
// status prints one line per target and a summary "HDR=on|off|mixed|unsupported". Exit code 0 on success.
using System;
using System.Runtime.InteropServices;

static class HdrToggle {
  [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint f, out uint np, out uint nm);
  [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint f, ref uint np, IntPtr paths, ref uint nm, IntPtr modes, IntPtr topo);
  [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(IntPtr hdr);
  [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(IntPtr hdr);

  const uint QDC_ONLY_ACTIVE_PATHS = 2;
  const int PATH_SIZE = 72, MODE_SIZE = 64;

  static IntPtr Header(IntPtr path, int type, int size) {
    IntPtr b = Marshal.AllocHGlobal(size);
    for (int k = 0; k < size; k++) Marshal.WriteByte(b, k, 0);
    Marshal.WriteInt32(b, 0, type); Marshal.WriteInt32(b, 4, size);
    Marshal.WriteInt64(b, 8, Marshal.ReadInt64(path, 20));   // targetInfo.adapterId
    Marshal.WriteInt32(b, 16, Marshal.ReadInt32(path, 28));  // targetInfo.id
    return b;
  }

  // Returns bit0 = supported, bit1 = enabled; -1 on failure.
  static int Get(IntPtr path) {
    IntPtr b = Header(path, 9, 32);
    try {
      if (DisplayConfigGetDeviceInfo(b) != 0) return -1;
      return Marshal.ReadInt32(b, 20) & 3;
    } finally { Marshal.FreeHGlobal(b); }
  }

  static int Set(IntPtr path, bool on) {
    IntPtr b = Header(path, 10, 24);
    try {
      Marshal.WriteInt32(b, 20, on ? 1 : 0);
      return DisplayConfigSetDeviceInfo(b);
    } finally { Marshal.FreeHGlobal(b); }
  }

  static int Main(string[] args) {
    string cmd = args.Length > 0 ? args[0].ToLowerInvariant() : "status";
    if (cmd != "status" && cmd != "on" && cmd != "off") { Console.Error.WriteLine("usage: HdrToggle status|on|off"); return 2; }
    uint np, nm;
    if (GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, out np, out nm) != 0) { Console.WriteLine("GetDisplayConfigBufferSizes failed"); return 1; }
    IntPtr paths = Marshal.AllocHGlobal((int)np * PATH_SIZE), modes = Marshal.AllocHGlobal((int)nm * MODE_SIZE + 8);
    if (QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, ref np, paths, ref nm, modes, IntPtr.Zero) != 0) { Console.WriteLine("QueryDisplayConfig failed"); return 1; }
    int supported = 0, enabled = 0, rc = 0;
    for (int i = 0; i < np; i++) {
      IntPtr p = paths + i * PATH_SIZE;
      int s = Get(p);
      if (s < 0) { Console.WriteLine("path {0}: query failed", i); continue; }
      bool sup = (s & 1) != 0, en = (s & 2) != 0;
      if (!sup) { Console.WriteLine("path {0}: advancedColorSupported=0 (skipped)", i); continue; }
      supported++;
      if (cmd != "status" && en != (cmd == "on")) {
        int r = Set(p, cmd == "on");
        if (r != 0) { Console.WriteLine("path {0}: set failed rc={1}", i, r); rc = 1; }
        System.Threading.Thread.Sleep(500);
        s = Get(p); en = s >= 0 && (s & 2) != 0;
      }
      if (en) enabled++;
      Console.WriteLine("path {0}: advancedColorSupported=1 advancedColorEnabled={1}", i, en ? 1 : 0);
    }
    string state = supported == 0 ? "unsupported" : enabled == 0 ? "off" : enabled == supported ? "on" : "mixed";
    Console.WriteLine("HDR=" + state);
    if (cmd != "status" && supported > 0 && state != cmd) rc = 1;
    return rc;
  }
}
