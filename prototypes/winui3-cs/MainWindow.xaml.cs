using System.Runtime.InteropServices;
using Microsoft.UI;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Windows.Graphics;
using VirtualKey = Windows.System.VirtualKey;
using WinRT.Interop;

namespace Lanterna;

public sealed unsafe partial class MainWindow : Window
{
    static nint s_host;
    readonly nint hwnd;
    readonly AppWindow appWindow;
    readonly Player player;
    readonly DispatcherQueueTimer idleTimer;
    DispatcherQueueTimer? measureTimer;
    bool activatedOnce;
    bool barVisible = true;
    bool cursorHidden;
    bool pointerOnBar;
    bool dragging;
    bool updating;
    double shownDuration = -1;

    public MainWindow()
    {
        player = Program.Player!;
        InitializeComponent();
        SystemBackdrop = new TransparentBackdrop();
        hwnd = WindowNative.GetWindowHandle(this);
        appWindow = AppWindow.GetFromWindowId(Win32Interop.GetWindowIdFromWindow(hwnd));

        // Black everywhere: class brush, title bar, no backdrop.
        Native.SetClassLongPtr(hwnd, Native.GCLP_HBRUSHBACKGROUND, Native.GetStockObject(Native.BLACK_BRUSH));
        int dark = 1;
        Native.DwmSetWindowAttribute(hwnd, 20, &dark, 4);
        var tb = appWindow.TitleBar;
        tb.BackgroundColor = tb.InactiveBackgroundColor = Colors.Black;
        tb.ButtonBackgroundColor = tb.ButtonInactiveBackgroundColor = Colors.Black;
        tb.ForegroundColor = Colors.White;
        appWindow.ResizeClient(new SizeInt32(1280, 720));
        if (Program.TopMost && appWindow.Presenter is OverlappedPresenter op) op.IsAlwaysOnTop = true;

        // Video host child window (mpv creates its own child inside it).
        Native.GetClientRect(hwnd, out var rc);
        Native.RegisterVideoHostClass("LanternaVideoHost");
        s_host = Native.CreateWindowEx(0, "LanternaVideoHost", null,
            Native.WS_CHILD | Native.WS_VISIBLE | Native.WS_CLIPCHILDREN,
            0, 0, rc.Right, rc.Bottom, hwnd, 0, 0, 0);
        Native.SetWindowPos(s_host, Native.HWND_BOTTOM, 0, 0, 0, 0, Native.SWP_NOMOVE | Native.SWP_NOSIZE | Native.SWP_NOACTIVATE);
        Native.SetWindowSubclass(hwnd, &SubclassProc, 1, 0);
        player.SetVideoWindow(s_host, DispatcherQueue);
        Program.Log($"host created {s_host:X}");
        if (Program.Debug) DumpChildren(hwnd, 0);

        idleTimer = DispatcherQueue.CreateTimer();
        idleTimer.Interval = TimeSpan.FromSeconds(2);
        idleTimer.IsRepeating = false;
        idleTimer.Tick += (_, _) => HideBar();

        player.StateChanged += Refresh;
        player.FirstFrame += OnFirstFrame;
        player.Failed += msg => { ErrorText.Text = msg; ErrorText.Visibility = Visibility.Visible; ShowBar(); };

        Root.PointerMoved += (_, _) => OnPointerActivity();
        Root.PointerPressed += (_, _) => OnPointerActivity();
        Root.DoubleTapped += (_, _) => ToggleFullscreen();
        Root.KeyDown += OnKeyDown;
        Bar.PointerEntered += (_, _) => { pointerOnBar = true; ShowBar(); };
        Bar.PointerExited += (_, _) => { pointerOnBar = false; idleTimer.Start(); };
        Bar.DoubleTapped += (_, e) => e.Handled = true;
        PlayButton.Click += (_, _) => player.Command("cycle", "pause");
        VolSlider.ValueChanged += (_, e) => { if (!updating) player.Command("set", "volume", ((int)e.NewValue).ToString()); };
        SeekSlider.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, _) => dragging = true), true);
        SeekSlider.AddHandler(UIElement.PointerReleasedEvent, new PointerEventHandler((_, _) => EndDrag()), true);
        SeekSlider.AddHandler(UIElement.PointerCaptureLostEvent, new PointerEventHandler((_, _) => EndDrag()), true);
        SeekSlider.ValueChanged += (_, e) =>
        {
            if (updating) return;
            player.Command("seek", e.NewValue.ToString("F2", System.Globalization.CultureInfo.InvariantCulture),
                dragging ? "absolute+keyframes" : "absolute+exact");
        };

        Activated += OnActivated;
        Closed += (_, _) => player.Shutdown();
        Root.Loaded += (_, _) => Root.Focus(FocusState.Programmatic);
        idleTimer.Start();
        if (Program.Debug)
        {
            dbg = DispatcherQueue.CreateTimer();
            dbg.Interval = TimeSpan.FromSeconds(3);
            dbg.IsRepeating = false;
            dbg.Tick += (_, _) =>
            {
                Native.GetClientRect(hwnd, out var r);
                var pt = new Native.POINT { X = r.Right / 2, Y = r.Bottom / 2 };
                Native.ClientToScreen(hwnd, ref pt);
                Native.SetCursorPos(pt.X, pt.Y);
                Native.mouse_event(1, 4, 0, 0, 0); Native.mouse_event(1, -4, 0, 0, 0);
                char* buf = stackalloc char[256];
                nint h = Native.WindowFromPoint(pt);
                int n = Native.GetClassName(h, buf, 256);
                Program.Log($"WindowFromPoint(center)={h:X} {new string(buf, 0, n)} top={hwnd:X} host={s_host:X}");
            };
            dbg.Start();
        }
    }

    void EndDrag()
    {
        if (!dragging) return;
        dragging = false;
        player.Command("seek", SeekSlider.Value.ToString("F2", System.Globalization.CultureInfo.InvariantCulture), "absolute+exact");
    }

    void OnActivated(object sender, WindowActivatedEventArgs e)
    {
        if (activatedOnce || e.WindowActivationState == WindowActivationState.Deactivated) return;
        activatedOnce = true;
        double ms = Timing.NowMs();
        windowMs = ms;
        Program.Log($"window activated {ms:F0}");
        Root.Focus(FocusState.Programmatic);
    }
    double windowMs = -1;

    void OnFirstFrame()
    {
        if (!Program.Measure) return;
        measureTimer = DispatcherQueue.CreateTimer();
        measureTimer.Interval = TimeSpan.FromMilliseconds(300);
        measureTimer.IsRepeating = false;
        measureTimer.Tick += (_, _) =>
        {
            measureTimer.Stop();
            string line = $"LANTERNA_TIMING {{\"impl\":\"winui3-cs\",\"window_ms\":{(long)Math.Round(windowMs)},\"loaded_ms\":{(long)Math.Round(player.LoadedMs)},\"first_frame_ms\":{(long)Math.Round(player.FirstFrameMs)}}}";
            Timing.WriteStdout(line);
            try { File.AppendAllText(Path.Combine(AppContext.BaseDirectory, "timings.log"), line + "\n"); } catch { }
            Close();
        };
        measureTimer.Start();
    }

    // ---- overlay ----

    void OnPointerActivity()
    {
        Program.Log("pointer");
        if (cursorHidden) { Native.ShowCursor(true); cursorHidden = false; }
        ShowBar();
    }

    void ShowBar()
    {
        idleTimer.Stop();
        if (!barVisible) { barVisible = true; Bar.IsHitTestVisible = true; Animate(1, 150); Refresh(); }
        idleTimer.Start();
    }

    void HideBar()
    {
        Program.Log("hidebar");
        if (Program.NoHide) return;
        if (pointerOnBar || dragging) { idleTimer.Start(); return; }
        if (barVisible) { barVisible = false; Bar.IsHitTestVisible = false; Animate(0, 300); }
        if (!cursorHidden && !Program.KeepCursor) { Native.ShowCursor(false); cursorHidden = true; }
    }

    DispatcherQueueTimer? fadeTimer, dbg;
    long fadeStartTicks;
    double fadeFrom, fadeTo;
    int fadeMs;

    // Opacity fade driven by a 60 Hz UI timer. (Compositor-driven Storyboard / Visual animations were tried first and
    // stalled mid-fade in this configuration: the XAML island only presented frames when the tree was dirtied.)
    void Animate(double to, int ms)
    {
        fadeFrom = Bar.Opacity; fadeTo = to; fadeMs = ms;
        fadeStartTicks = Environment.TickCount64;
        if (fadeTimer == null)
        {
            fadeTimer = DispatcherQueue.CreateTimer();
            fadeTimer.Interval = TimeSpan.FromMilliseconds(16);
            fadeTimer.Tick += (_, _) =>
            {
                double t = Math.Min(1.0, (Environment.TickCount64 - fadeStartTicks) / (double)fadeMs);
                Bar.Opacity = fadeFrom + (fadeTo - fadeFrom) * t;
                if (t >= 1.0) fadeTimer!.Stop();
            };
        }
        fadeTimer.Start();
    }

    static string Fmt(double s)
    {
        if (double.IsNaN(s) || s < 0) s = 0;
        var t = TimeSpan.FromSeconds(Math.Floor(s));
        return t.TotalHours >= 1 ? $"{(int)t.TotalHours}:{t.Minutes:00}:{t.Seconds:00}" : $"{t.Minutes}:{t.Seconds:00}";
    }

    void Refresh()
    {
        if (!barVisible) return;
        updating = true;
        double dur = player.Dur, pos = player.Pos;
        if (dur != shownDuration)
        {
            shownDuration = dur;
            SeekSlider.Maximum = dur > 0 ? dur : 1;
            DurText.Text = Fmt(dur);
        }
        if (!dragging)
        {
            SeekSlider.Value = pos;
            PosText.Text = Fmt(pos);
        }
        PlayIcon.Glyph = player.Paused ? "" : "";
        if (Math.Abs(VolSlider.Value - player.Volume) > 0.5) VolSlider.Value = player.Volume;
        updating = false;
    }

    // ---- input ----

    void OnKeyDown(object sender, KeyRoutedEventArgs e)
    {
        switch (e.Key)
        {
            case VirtualKey.Space: player.Command("cycle", "pause"); break;
            case VirtualKey.Left: player.Command("seek", "-5", "relative"); break;
            case VirtualKey.Right: player.Command("seek", "5", "relative"); break;
            case VirtualKey.Up: player.Command("add", "volume", "5"); break;
            case VirtualKey.Down: player.Command("add", "volume", "-5"); break;
            case VirtualKey.F: ToggleFullscreen(); break;
            case VirtualKey.Escape: if (appWindow.Presenter.Kind == AppWindowPresenterKind.FullScreen) ToggleFullscreen(); break;
            case VirtualKey.Q: Close(); break;
            default: return;
        }
        e.Handled = true;
        if (e.Key is VirtualKey.Up or VirtualKey.Down or VirtualKey.Left or VirtualKey.Right) ShowBar();
    }

    void ToggleFullscreen()
    {
        if (appWindow.Presenter.Kind == AppWindowPresenterKind.FullScreen)
            appWindow.SetPresenter(AppWindowPresenterKind.Default);
        else
            appWindow.SetPresenter(AppWindowPresenterKind.FullScreen);
    }

    // ---- native glue: keep the video host exactly the size of the client area, synchronously with WM_SIZE ----

    [UnmanagedCallersOnly]
    static nint SubclassProc(nint h, uint msg, nint w, nint l, nint id, nint data)
    {
        nint r = Native.DefSubclassProc(h, msg, w, l);
        if (msg == Native.WM_SIZE && s_host != 0)
        {
            Native.GetClientRect(h, out var rc);
            Native.SetWindowPos(s_host, Native.HWND_BOTTOM, 0, 0, rc.Right, rc.Bottom, Native.SWP_NOACTIVATE); // also re-asserts z-order below the XAML bridge
            nint child = Native.GetWindow(s_host, 5 /*GW_CHILD*/);
            if (child != 0)
                Native.SetWindowPos(child, 0, 0, 0, rc.Right, rc.Bottom, Native.SWP_NOZORDER | Native.SWP_NOACTIVATE);
        }
        return r;
    }

    static void DumpChildren(nint parent, int depth)
    {
        char* buf = stackalloc char[256];
        nint c = Native.GetWindow(parent, 5);
        while (c != 0)
        {
            int n = Native.GetClassName(c, buf, 256);
            Native.GetClientRect(c, out var r);
            Program.Log($"{new string(' ', depth * 2)}child {c:X} class={new string(buf, 0, n)} {r.Right}x{r.Bottom}");
            DumpChildren(c, depth + 1);
            c = Native.GetWindow(c, 2 /*GW_HWNDNEXT*/);
        }
    }
}
