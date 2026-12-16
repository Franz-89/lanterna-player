using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;

namespace Lanterna;

// libmpv wrapper. Context creation + options run on a worker thread started in Main (before WinUI starts);
// mpv_initialize + loadfile run as soon as the UI thread publishes the video host HWND.
// Events are drained on a dedicated thread woken by mpv_set_wakeup_callback (accurate timestamps);
// state is marshalled to the UI thread through DispatcherQueue.
internal sealed unsafe class Player
{
    static Player? instance;
    readonly string? file;
    nint ctx;
    nint wid;
    readonly ManualResetEventSlim hwndReady = new();
    readonly SemaphoreSlim wake = new(0);
    volatile bool stop;
    volatile bool ready;
    Thread? thread;
    DispatcherQueue? ui;
    int uiQueued;

    // Latest values (written by the event thread, read on the UI thread).
    public volatile bool Paused;
    long posBits, durBits, volBits;
    public double Pos => BitConverter.Int64BitsToDouble(Interlocked.Read(ref posBits));
    public double Dur => BitConverter.Int64BitsToDouble(Interlocked.Read(ref durBits));
    public double Volume => BitConverter.Int64BitsToDouble(Interlocked.Read(ref volBits));

    public double LoadedMs = -1, FirstFrameMs = -1;
    bool loaded;

    public event Action? StateChanged;   // raised on the UI thread
    public event Action? FirstFrame;     // raised on the UI thread
    public event Action<string>? Failed; // raised on the UI thread

    public Player(string? file)
    {
        this.file = file;
        instance = this;
        posBits = BitConverter.DoubleToInt64Bits(0);
        durBits = BitConverter.DoubleToInt64Bits(0);
        volBits = BitConverter.DoubleToInt64Bits(100);
    }

    public void StartEarly()
    {
        thread = new Thread(Run) { IsBackground = true, Name = "mpv" };
        thread.Start();
    }

    // Called on the UI thread once the child HWND exists.
    public void SetVideoWindow(nint hwnd, DispatcherQueue dispatcher)
    {
        ui = dispatcher;
        wid = hwnd;
        hwndReady.Set();
    }

    [UnmanagedCallersOnly]
    static void OnWakeup(nint data) => instance?.wake.Release();

    void Run()
    {
        ctx = Mpv.mpv_create();
        Mpv.Option(ctx, "vo", "gpu-next");
        Mpv.Option(ctx, "gpu-api", "d3d11");
        Mpv.Option(ctx, "hwdec", "auto-safe");
        Mpv.Option(ctx, "osc", "no");
        Mpv.Option(ctx, "osd-level", "0");
        Mpv.Option(ctx, "input-default-bindings", "no");
        Mpv.Option(ctx, "input-vo-keyboard", "no");
        Mpv.Option(ctx, "keep-open", "yes");
        Mpv.Option(ctx, "idle", "yes");
        Program.Log("mpv created");

        hwndReady.Wait();
        Mpv.Option(ctx, "wid", ((long)wid).ToString());
        int rc = Mpv.mpv_initialize(ctx);
        Program.Log($"mpv_initialize rc={rc}");
        Mpv.mpv_observe_property(ctx, 1, "time-pos", Mpv.FORMAT_DOUBLE);
        Mpv.mpv_observe_property(ctx, 2, "duration", Mpv.FORMAT_DOUBLE);
        Mpv.mpv_observe_property(ctx, 3, "pause", Mpv.FORMAT_FLAG);
        Mpv.mpv_observe_property(ctx, 4, "volume", Mpv.FORMAT_DOUBLE);
        if (Program.Debug) { Mpv.mpv_observe_property(ctx, 5, "sid", Mpv.FORMAT_STRING); Mpv.mpv_observe_property(ctx, 6, "sub-text", Mpv.FORMAT_STRING); Mpv.mpv_observe_property(ctx, 7, "current-vo", Mpv.FORMAT_STRING); Mpv.mpv_observe_property(ctx, 8, "hwdec-current", Mpv.FORMAT_STRING); }
        Mpv.mpv_set_wakeup_callback(ctx, &OnWakeup, 0);
        if (file != null) Mpv.Command(ctx, "loadfile", file);
        ready = true;
        Program.Log("loadfile issued");

        while (!stop)
        {
            wake.Wait();
            if (stop) break;
            for (;;)
            {
                var ev = Mpv.mpv_wait_event(ctx, 0);
                if (ev->EventId == Mpv.EVENT_NONE) break;
                if (Handle(ev)) { stop = true; break; }
            }
        }
        Mpv.mpv_terminate_destroy(ctx);
    }

    bool Handle(Mpv.Event* ev)
    {
        switch (ev->EventId)
        {
            case Mpv.EVENT_SHUTDOWN: return true;
            case Mpv.EVENT_FILE_LOADED:
                LoadedMs = Timing.NowMs();
                loaded = true;
                if (Program.Sid1) Mpv.Command(ctx, "set", "sid", "1"); // test aid: the sample's ASS track is not flagged default
                Program.Log("file loaded");
                break;
            case Mpv.EVENT_PLAYBACK_RESTART:
                if (loaded && FirstFrameMs < 0)
                {
                    FirstFrameMs = Timing.NowMs();
                    Program.Log("first frame");
                    ui?.TryEnqueue(() => FirstFrame?.Invoke());
                }
                break;
            case Mpv.EVENT_END_FILE:
                var ef = (Mpv.EventEndFile*)ev->Data;
                if (ef != null && ef->Reason == 4) // MPV_END_FILE_REASON_ERROR
                {
                    int err = ef->Error;
                    Program.Log($"end-file error {err}");
                    ui?.TryEnqueue(() => Failed?.Invoke($"Cannot play file (mpv error {err})"));
                }
                break;
            case Mpv.EVENT_PROPERTY_CHANGE:
                var p = (Mpv.EventProperty*)ev->Data;
                if (p->Format == Mpv.FORMAT_NONE) break;
                string name = Marshal.PtrToStringUTF8((nint)p->Name)!;
                switch (name)
                {
                    case "time-pos": { double v = *(double*)p->Data; if (Program.Debug && Math.Abs(v - Pos) > 1.0) Program.Log($"seek-jump to {v}"); Interlocked.Exchange(ref posBits, BitConverter.DoubleToInt64Bits(v)); break; }
                    case "duration": Interlocked.Exchange(ref durBits, BitConverter.DoubleToInt64Bits(*(double*)p->Data)); break;
                    case "volume": Interlocked.Exchange(ref volBits, BitConverter.DoubleToInt64Bits(*(double*)p->Data)); Program.Log($"volume={*(double*)p->Data}"); break;
                    case "sid": case "sub-text": case "current-vo": case "hwdec-current": Program.Log($"{name}={Marshal.PtrToStringUTF8(*(nint*)p->Data)}"); break;
                    case "pause": Paused = *(int*)p->Data != 0; Program.Log($"pause={Paused}"); break;
                }
                if (Interlocked.Exchange(ref uiQueued, 1) == 0)
                    ui?.TryEnqueue(() => { Interlocked.Exchange(ref uiQueued, 0); StateChanged?.Invoke(); });
                break;
        }
        return false;
    }

    public void Command(params string[] args)
    {
        if (ready) Mpv.Command(ctx, args);
    }

    public void Shutdown()
    {
        stop = true;
        hwndReady.Set();
        wake.Release();
        thread?.Join(3000);
    }
}
