using System.Text;

namespace Lanterna;

// Time origin t0 = process creation time (GetProcessTimes); milestones from GetSystemTimePreciseAsFileTime.
internal static unsafe class Timing
{
    static long t0;

    public static void Init()
    {
        Native.GetProcessTimes(Native.GetCurrentProcess(), out t0, out _, out _, out _);
    }

    public static double NowMs()
    {
        Native.GetSystemTimePreciseAsFileTime(out long now);
        return (now - t0) / 10000.0;
    }

    public static void WriteStdout(string line)
    {
        Native.AttachConsole(-1); // ATTACH_PARENT_PROCESS
        nint h = Native.GetStdHandle(-11);
        if (h == 0 || h == -1)
            h = Native.CreateFile("CONOUT$", 0x40000000, 3, 0, 3, 0, 0);
        if (h == 0 || h == -1) return;
        var bytes = Encoding.UTF8.GetBytes(line + "\r\n");
        fixed (byte* p = bytes) Native.WriteFile(h, p, bytes.Length, out _, 0);
    }
}
