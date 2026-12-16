using System; using System.Runtime.InteropServices;
static class P2 {
  [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint f, out uint np, out uint nm);
  [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint f, ref uint np, IntPtr paths, ref uint nm, IntPtr modes, IntPtr topo);
  [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(IntPtr hdr);
  static int Main() {
    uint np, nm; GetDisplayConfigBufferSizes(2, out np, out nm);
    IntPtr paths = Marshal.AllocHGlobal((int)np * 72), modes = Marshal.AllocHGlobal((int)nm * 64);
    if (QueryDisplayConfig(2, ref np, paths, ref nm, modes, IntPtr.Zero) != 0) { Console.WriteLine("QueryDisplayConfig failed"); return 1; }
    for (int i = 0; i < np; i++) {
      IntPtr p = paths + i * 72; IntPtr b = Marshal.AllocHGlobal(32);
      for (int k = 0; k < 32; k++) Marshal.WriteByte(b, k, 0);
      Marshal.WriteInt32(b, 0, 9); Marshal.WriteInt32(b, 4, 32);
      Marshal.WriteInt64(b, 8, Marshal.ReadInt64(p, 20)); Marshal.WriteInt32(b, 16, Marshal.ReadInt32(p, 28));
      int r = DisplayConfigGetDeviceInfo(b); uint v = (uint)Marshal.ReadInt32(b, 20);
      Console.WriteLine("path {0}: rc={1} advancedColorSupported={2} advancedColorEnabled={3} wideColorEnforced={4} forceDisabled={5} bitsPerChannel={6}", i, r, v & 1, (v >> 1) & 1, (v >> 2) & 1, (v >> 3) & 1, Marshal.ReadInt32(b, 28));
    }
    return 0;
  }
}
