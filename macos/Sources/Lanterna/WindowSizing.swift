import AppKit
import LanternaCore

/// The window size when a video opens, for the "Dimensione finestra" setting (port of `scaled_client_size` and
/// `place_around_center` in `windows/src/window.rs`). Pure: the window only gathers the numbers.
enum WindowSizing {
    /// The scale of a mode: video pixels per screen pixel; `nil` for Personalizzata, which leaves the window alone.
    static func scale(for mode: WindowSize) -> CGFloat? {
        switch mode {
        case .half: 0.5
        case .original: 1
        case .double: 2
        case .custom: nil
        }
    }

    /// Content size in points that shows `video` (pixels) at `scale` screen pixels per video pixel. `backing` is
    /// the screen's backing scale factor (2 on Retina), so original size is one video pixel per backing pixel.
    /// The size never exceeds `available` (the work area minus the window frame) and never goes below `minimum`,
    /// always keeping the video's aspect ratio; the work area wins when the minimum does not fit.
    static func contentSize(video: NSSize, scale: CGFloat, backing: CGFloat, available: NSSize, minimum: NSSize) -> NSSize {
        let vw = max(video.width, 1), vh = max(video.height, 1)
        let aw = max(available.width, 0), ah = max(available.height, 0)
        let factor = scale / max(backing, 1)
        let lowest = max(minimum.width / vw, minimum.height / vh)
        let highest = min(aw / vw, ah / vh)
        let k = min(max(factor, lowest), highest)
        return NSSize(width: (vw * k).rounded(), height: (vh * k).rounded())
    }

    /// The window frame of size `outer` around `center`, moved back inside `work` if it would leave it.
    static func frame(around center: NSPoint, outer: NSSize, in work: NSRect) -> NSRect {
        let x = min(max(center.x - outer.width / 2, work.minX), max(work.maxX - outer.width, work.minX))
        let y = min(max(center.y - outer.height / 2, work.minY), max(work.maxY - outer.height, work.minY))
        return NSRect(x: x.rounded(), y: y.rounded(), width: outer.width, height: outer.height)
    }
}
