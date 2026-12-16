// Reports every DXGI output's colour space and luminance (IDXGIOutput6::GetDesc1). ColorSpace 12 = HDR10
// (G2084 / BT.2020) means Windows HDR ("Use HDR") is on for that display; 0 = SDR sRGB.
using System;
using System.Runtime.InteropServices;

[ComImport, Guid("770aae78-f26f-4dba-a829-253c83d1b387"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IFactory1 {
  void p0(); void p1(); void p2(); void p3();                       // IDXGIObject
  void p4(); void p5(); void p6(); void p7(); void p8();            // IDXGIFactory
  [PreserveSig] int EnumAdapters1(uint i, [MarshalAs(UnmanagedType.IUnknown)] out object adapter);
}
[ComImport, Guid("2411e7e1-12ac-4ccf-bd14-9798e8534dc0"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAdapter {
  void p0(); void p1(); void p2(); void p3();
  [PreserveSig] int EnumOutputs(uint i, [MarshalAs(UnmanagedType.IUnknown)] out object output);
}
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
struct OutputDesc1 {
  [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
  public int L, T, R, B; public int Attached; public int Rotation; public IntPtr Monitor;
  public uint BitsPerColor; public int ColorSpace;
  public float Rx, Ry, Gx, Gy, Bx, By, Wx, Wy; public float MinLum, MaxLum, MaxFullFrameLum;
}
[ComImport, Guid("068346e8-aaec-4b84-add7-137f513f77a1"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IOutput6 {
  void p0(); void p1(); void p2(); void p3();                                                   // IDXGIObject
  void o0(); void o1(); void o2(); void o3(); void o4(); void o5(); void o6(); void o7(); void o8(); void o9(); void o10(); void o11(); // IDXGIOutput
  void q0(); void q1(); void q2(); void q3();                                                   // Output1
  void r0(); void r1(); void r2(); void r3();                                                   // Output2..5
  [PreserveSig] int GetDesc1(out OutputDesc1 d);
}
static class P {
  [DllImport("dxgi.dll")] static extern int CreateDXGIFactory1(ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object f);
  static int Main() {
    var iid = typeof(IFactory1).GUID; object fo;
    if (CreateDXGIFactory1(ref iid, out fo) != 0) { Console.WriteLine("no DXGI factory"); return 1; }
    var f = (IFactory1)fo; object ao; int found = 0;
    for (uint a = 0; f.EnumAdapters1(a, out ao) == 0; a++) {
      var ad = (IAdapter)ao; object oo;
      for (uint o = 0; ad.EnumOutputs(o, out oo) == 0; o++) {
        IntPtr unk = Marshal.GetIUnknownForObject(oo), p6; var g = typeof(IOutput6).GUID;
        if (Marshal.QueryInterface(unk, ref g, out p6) != 0) { Console.WriteLine("adapter {0} output {1}: no IDXGIOutput6", a, o); continue; }
        OutputDesc1 d; ((IOutput6)Marshal.GetObjectForIUnknown(p6)).GetDesc1(out d); found++;
        string cs = d.ColorSpace == 12 ? "RGB_FULL_G2084_NONE_P2020 (HDR10, Windows HDR ON)" : d.ColorSpace == 0 ? "RGB_FULL_G22_NONE_P709 (SDR)" : "other";
        Console.WriteLine("adapter {0} output {1} {2}: ColorSpace={3} {4}; BitsPerColor={5}; MinLuminance={6} MaxLuminance={7} MaxFullFrame={8}; primaries R({9:F3},{10:F3}) G({11:F3},{12:F3}) B({13:F3},{14:F3})",
          a, o, d.DeviceName, d.ColorSpace, cs, d.BitsPerColor, d.MinLum, d.MaxLum, d.MaxFullFrameLum, d.Rx, d.Ry, d.Gx, d.Gy, d.Bx, d.By);
      }
    }
    if (found == 0) Console.WriteLine("no outputs");
    return 0;
  }
}
