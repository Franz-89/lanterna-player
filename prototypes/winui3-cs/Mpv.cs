using System.Runtime.InteropServices;
using System.Text;

namespace Lanterna;

internal static unsafe partial class Mpv
{
    const string Lib = "libmpv-2";

    public const int EVENT_NONE = 0, EVENT_SHUTDOWN = 1, EVENT_END_FILE = 7, EVENT_FILE_LOADED = 8,
        EVENT_PLAYBACK_RESTART = 21, EVENT_PROPERTY_CHANGE = 22;
    public const int FORMAT_NONE = 0, FORMAT_STRING = 1, FORMAT_FLAG = 3, FORMAT_INT64 = 4, FORMAT_DOUBLE = 5;

    [StructLayout(LayoutKind.Sequential)]
    public struct Event { public int EventId; public int Error; public ulong ReplyUserdata; public void* Data; }

    [StructLayout(LayoutKind.Sequential)]
    public struct EventProperty { public byte* Name; public int Format; public void* Data; }

    [StructLayout(LayoutKind.Sequential)]
    public struct EventEndFile { public int Reason; public int Error; }

    [LibraryImport(Lib)] public static partial nint mpv_create();
    [LibraryImport(Lib)] public static partial int mpv_initialize(nint ctx);
    [LibraryImport(Lib)] public static partial void mpv_terminate_destroy(nint ctx);
    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    public static partial int mpv_set_option_string(nint ctx, string name, string data);
    [LibraryImport(Lib, StringMarshalling = StringMarshalling.Utf8)]
    public static partial int mpv_observe_property(nint ctx, ulong userdata, string name, int format);
    [LibraryImport(Lib)] public static partial int mpv_command_async(nint ctx, ulong userdata, byte** args);
    [LibraryImport(Lib)] public static partial Event* mpv_wait_event(nint ctx, double timeout);
    [LibraryImport(Lib)] public static partial void mpv_set_wakeup_callback(nint ctx, delegate* unmanaged<nint, void> cb, nint data);

    public static int Option(nint ctx, string n, string v) => mpv_set_option_string(ctx, n, v);

    // Fire-and-forget command (never blocks the caller).
    public static void Command(nint ctx, params string[] args)
    {
        var ptrs = new byte*[args.Length + 1];
        try
        {
            for (int i = 0; i < args.Length; i++)
            {
                int n = Encoding.UTF8.GetByteCount(args[i]);
                var p = (byte*)NativeMemory.Alloc((nuint)n + 1);
                Encoding.UTF8.GetBytes(args[i], new Span<byte>(p, n));
                p[n] = 0;
                ptrs[i] = p;
            }
            ptrs[args.Length] = null;
            fixed (byte** pp = ptrs) mpv_command_async(ctx, 0, pp);
        }
        finally
        {
            for (int i = 0; i < args.Length; i++) NativeMemory.Free(ptrs[i]);
        }
    }
}
