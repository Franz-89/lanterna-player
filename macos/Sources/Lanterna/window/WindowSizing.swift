import AppKit
import LanternaCore

/// The window size when a video opens, for the "Dimensione finestra" setting. The rules are the core's (the same
/// ones Windows and Linux use); the window only gathers the numbers and applies the answer.
enum WindowSizing {
    /// The scale of a mode: video pixels per screen pixel; `nil` for Personalizzata, which leaves the window alone.
    static func scale(for mode: WindowSize) -> CGFloat? {
        windowScale(mode: mode).map { CGFloat($0) }
    }

    /// Content size in points that shows `video` (pixels) at `scale` screen pixels per video pixel. `backing` is
    /// the screen's backing scale factor (2 on Retina), so original size is one video pixel per backing pixel.
    /// The size never exceeds `available` (the work area minus the window frame) and never goes below `minimum`,
    /// always keeping the video's aspect ratio; the work area wins when the minimum does not fit.
    static func contentSize(video: NSSize, scale: CGFloat, backing: CGFloat, available: NSSize, minimum: NSSize) -> NSSize {
        NSSize(
            windowContentSize(
                video: GeoSize(video), scale: Double(scale), backing: Double(backing), available: GeoSize(available),
                minimum: GeoSize(minimum)))
    }

    /// The window frame of size `outer` around `center`, moved back inside `work` if it would leave it.
    static func frame(around center: NSPoint, outer: NSSize, in work: NSRect) -> NSRect {
        let origin = windowOriginAround(center: GeoPoint(x: Double(center.x), y: Double(center.y)), outer: GeoSize(outer), work: GeoFrame(work))
        return NSRect(x: origin.x, y: origin.y, width: outer.width, height: outer.height)
    }

    /// What a change of the "Window size" setting does to the open video's window.
    enum RefitAction { case dropPending, none, fit }

    /// Custom leaves the window alone (and forgets a fit that was waiting); the compact window is not a video window.
    static func refitAction(mode: WindowSize, compactLayout: Bool) -> RefitAction {
        if mode == .custom { return .dropPending }
        return compactLayout ? .none : .fit
    }

    /// Whether a fit that waited can run: a video window that is neither compact, nor Picture-in-Picture, nor fullscreen
    /// (the exit animation included), nor zoomed.
    static func deferredFitDue(compactLayout: Bool, pip: Bool, fullScreen: Bool, zoomed: Bool, leavingFullScreen: Bool) -> Bool {
        !compactLayout && !pip && !fullScreen && !zoomed && !leavingFullScreen
    }

    /// The largest size of the video's shape that fits `fraction` of `area` in both directions; with `enlarge`
    /// false a video that is smaller already keeps its size.
    static func fitted(video: NSSize, in area: NSSize, fraction: CGFloat, enlarge: Bool = true) -> NSSize {
        NSSize(fitInFraction(video: GeoSize(video), area: GeoSize(area), fraction: Double(fraction), enlarge: enlarge))
    }
}

extension GeoSize {
    init(_ size: NSSize) { self.init(width: Double(size.width), height: Double(size.height)) }
}

extension GeoFrame {
    init(_ rect: CGRect) {
        self.init(x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width), height: Double(rect.height))
    }
}

extension NSSize {
    init(_ size: GeoSize) { self.init(width: CGFloat(size.width), height: CGFloat(size.height)) }
}

extension CGRect {
    init(_ frame: GeoFrame) {
        self.init(x: CGFloat(frame.x), y: CGFloat(frame.y), width: CGFloat(frame.width), height: CGFloat(frame.height))
    }
}
