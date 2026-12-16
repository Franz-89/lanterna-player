using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace Lanterna;

public static class Program
{
    public static string? File;
    public static bool Measure;
    public static bool Debug;
    public static bool TopMost;
    public static bool NoHide;
    public static bool Sid1;
    public static bool KeepCursor;
    internal static Player? Player;

    [STAThread]
    public static void Main(string[] args)
    {
        Timing.Init();
        foreach (var a in args)
        {
            if (a == "--measure") Measure = true;
            else if (a == "--debug") Debug = true;
            else if (a == "--topmost") TopMost = true;
            else if (a == "--nohide") NoHide = true;
            else if (a == "--sid1") Sid1 = true;
            else if (a == "--keepcursor") KeepCursor = true;
            else if (File == null) File = a;
        }

        // Load libmpv and create the context on a worker thread while WinUI starts up.
        Player = new Player(File);
        Player.StartEarly();

        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(_ =>
        {
            var ctx = new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread());
            SynchronizationContext.SetSynchronizationContext(ctx);
            new App();
        });
    }

    public static void Log(string s)
    {
        if (!Debug) return;
        try { System.IO.File.AppendAllText(Path.Combine(AppContext.BaseDirectory, "debug.log"), $"{Timing.NowMs():F0} {s}\n"); } catch { }
    }
}
