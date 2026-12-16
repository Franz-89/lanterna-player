using System.Runtime.InteropServices;

namespace Lanterna;

internal static partial class Native
{
    [LibraryImport("kernel32.dll")] public static partial nint GetCurrentProcess();
    [LibraryImport("kernel32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool GetProcessTimes(nint h, out long creation, out long exit, out long kernel, out long user);
    [LibraryImport("kernel32.dll")] public static partial void GetSystemTimePreciseAsFileTime(out long ft);
    [LibraryImport("kernel32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool AttachConsole(int pid);
    [LibraryImport("kernel32.dll")] public static partial nint GetStdHandle(int which);
    [LibraryImport("kernel32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static unsafe partial bool WriteFile(nint h, byte* buf, int len, out int written, nint ov);
    [LibraryImport("kernel32.dll", EntryPoint = "CreateFileW", StringMarshalling = StringMarshalling.Utf16)]
    public static partial nint CreateFile(string name, uint access, uint share, nint sa, uint disp, uint flags, nint tmpl);

    [LibraryImport("user32.dll", EntryPoint = "CreateWindowExW", StringMarshalling = StringMarshalling.Utf16)]
    public static partial nint CreateWindowEx(uint exStyle, string cls, string? name, uint style, int x, int y, int w, int h, nint parent, nint menu, nint inst, nint param);
    [LibraryImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool SetWindowPos(nint h, nint after, int x, int y, int cx, int cy, uint flags);
    [LibraryImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool GetClientRect(nint h, out RECT r);
    [LibraryImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static unsafe partial bool EnumChildWindows(nint parent, delegate* unmanaged<nint, nint, int> proc, nint lParam);
    [LibraryImport("user32.dll", EntryPoint = "GetClassNameW", StringMarshalling = StringMarshalling.Utf16)]
    public static unsafe partial int GetClassName(nint h, char* buf, int max);
    [LibraryImport("user32.dll")] public static partial int ShowCursor([MarshalAs(UnmanagedType.Bool)] bool show);
    [LibraryImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool DestroyWindow(nint h);
    [LibraryImport("user32.dll", EntryPoint = "SetClassLongPtrW")]
    public static partial nint SetClassLongPtr(nint h, int idx, nint val);
    [LibraryImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    public static partial nint GetWindowLongPtr(nint h, int idx);
    [LibraryImport("user32.dll", EntryPoint = "SetWindowLongPtrW")]
    public static partial nint SetWindowLongPtr(nint h, int idx, nint val);
    [LibraryImport("user32.dll")] public static partial nint GetWindow(nint h, uint cmd);
    [LibraryImport("gdi32.dll")] public static partial nint GetStockObject(int i);
    [LibraryImport("comctl32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    public static unsafe partial bool SetWindowSubclass(nint h, delegate* unmanaged<nint, uint, nint, nint, nint, nint, nint> proc, nint id, nint data);
    [LibraryImport("comctl32.dll")]
    public static partial nint DefSubclassProc(nint h, uint msg, nint w, nint l);
    [LibraryImport("dwmapi.dll")]
    public static unsafe partial int DwmSetWindowAttribute(nint h, int attr, int* val, int size);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    public const uint WS_CHILD = 0x40000000, WS_VISIBLE = 0x10000000, WS_CLIPCHILDREN = 0x02000000, WS_CLIPSIBLINGS = 0x04000000;
    public const uint SS_BLACKRECT = 0x4;
    public const uint SWP_NOACTIVATE = 0x10, SWP_NOZORDER = 0x4, SWP_NOMOVE = 0x2, SWP_NOSIZE = 0x1;
    [LibraryImport("user32.dll")] public static partial nint WindowFromPoint(POINT p);
    [LibraryImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] public static partial bool SetCursorPos(int x, int y);
    [LibraryImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] public static partial bool ClientToScreen(nint h, ref POINT p);
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [LibraryImport("user32.dll")] public static partial void mouse_event(uint flags, int dx, int dy, uint data, nint extra);
    [StructLayout(LayoutKind.Sequential)]
    public struct WNDCLASSEX
    {
        public uint cbSize, style; public nint lpfnWndProc; public int cbClsExtra, cbWndExtra;
        public nint hInstance, hIcon, hCursor, hbrBackground, lpszMenuName, lpszClassName, hIconSm;
    }
    [LibraryImport("user32.dll", EntryPoint = "RegisterClassExW")] public static partial ushort RegisterClassEx(ref WNDCLASSEX wc);

    // Plain window class with a black background brush (DefWindowProc as the wndproc) for the video host.
    public static unsafe void RegisterVideoHostClass(string name)
    {
        nint defProc = System.Runtime.InteropServices.NativeLibrary.GetExport(System.Runtime.InteropServices.NativeLibrary.Load("user32.dll"), "DefWindowProcW");
        fixed (char* n = name)
        {
            var wc = new WNDCLASSEX { cbSize = (uint)sizeof(WNDCLASSEX), lpfnWndProc = defProc, hbrBackground = GetStockObject(BLACK_BRUSH), lpszClassName = (nint)n };
            RegisterClassEx(ref wc);
        }
    }
    public static readonly nint HWND_BOTTOM = 1;
    public const uint WM_SIZE = 0x5, WM_WINDOWPOSCHANGED = 0x47, WM_ERASEBKGND = 0x14;
    public const int GCLP_HBRUSHBACKGROUND = -10;
    public const int BLACK_BRUSH = 4;
}
