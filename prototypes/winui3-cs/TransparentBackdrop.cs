using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using Windows.UI.Composition;

namespace Lanterna;

// Transparent system backdrop: removes the opaque window background so the sibling HWND below can show through.
internal sealed partial class TransparentBackdrop : SystemBackdrop
{
    [StructLayout(LayoutKind.Sequential)]
    struct DispatcherQueueOptions { public int Size, ThreadType, ApartmentType; }

    [LibraryImport("CoreMessaging.dll")]
    private static partial int CreateDispatcherQueueController(DispatcherQueueOptions o, out nint controller);

    static nint s_controller;
    Compositor? compositor;

    protected override void OnTargetConnected(Microsoft.UI.Composition.ICompositionSupportsSystemBackdrop connectedTarget, XamlRoot xamlRoot)
    {
        try
        {
            if (s_controller == 0)
                CreateDispatcherQueueController(new DispatcherQueueOptions { Size = 12, ThreadType = 2, ApartmentType = 0 }, out s_controller);
            compositor ??= new Compositor();
            connectedTarget.SystemBackdrop = compositor.CreateColorBrush(Windows.UI.Color.FromArgb(0, 0, 0, 0));
        }
        catch (Exception ex) { Program.Log("backdrop failed: " + ex); }
    }

    protected override void OnTargetDisconnected(Microsoft.UI.Composition.ICompositionSupportsSystemBackdrop disconnectedTarget)
    {
        disconnectedTarget.SystemBackdrop = null;
    }
}
