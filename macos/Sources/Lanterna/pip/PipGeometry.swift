import CoreGraphics

/// Where the Picture-in-Picture window sits and how big it is. Pure geometry (AppKit coordinates: the
/// origin is the bottom left, y grows upwards), shared by the window and the tests.
enum PipGeometry {
    /// A window frame `width` wide whose picture has the given aspect (width / height).
    static func size(width: CGFloat, aspect: CGFloat) -> CGSize {
        CGSize(width: width, height: max((width / safe(aspect)).rounded(), 1))
    }

    /// The narrowest the window can get, still with the video's shape.
    static func minimumSize(aspect: CGFloat) -> CGSize {
        size(width: Theme.pipMinW, aspect: aspect)
    }

    /// First opening: the bottom right corner of the screen's usable area, `margin` from both edges.
    static func cornerFrame(in visible: CGRect, aspect: CGFloat, width: CGFloat = Theme.pipW, margin: CGFloat = Theme.pipMargin) -> CGRect {
        let fitted = size(width: min(width, max(visible.width - 2 * margin, Theme.pipMinW)), aspect: aspect)
        return clamped(
            CGRect(x: visible.maxX - margin - fitted.width, y: visible.minY + margin, width: fitted.width, height: fitted.height),
            to: visible)
    }

    /// The window keeps its width and its bottom right corner while the height follows a new video shape.
    static func refit(_ frame: CGRect, aspect: CGFloat, in visible: CGRect) -> CGRect {
        let fitted = size(width: max(frame.width, Theme.pipMinW), aspect: aspect)
        return clamped(CGRect(x: frame.maxX - fitted.width, y: frame.minY, width: fitted.width, height: fitted.height), to: visible)
    }

    /// Opening again in the same session: where the window was left, if it is still on a screen,
    /// otherwise the corner of `fallback`.
    static func reopenFrame(last: CGRect?, aspect: CGFloat, screens: [CGRect], fallback: CGRect) -> CGRect {
        guard let last, let screen = screens.first(where: { $0.intersects(last) }) else {
            return cornerFrame(in: fallback, aspect: aspect)
        }
        return refit(last, aspect: aspect, in: screen)
    }

    /// Moves the frame (never resizes it, unless it is larger than the area) so that it lies inside `area`.
    static func clamped(_ frame: CGRect, to area: CGRect) -> CGRect {
        var out = frame
        out.size.width = min(out.width, area.width)
        out.size.height = min(out.height, area.height)
        out.origin.x = min(max(out.minX, area.minX), area.maxX - out.width)
        out.origin.y = min(max(out.minY, area.minY), area.maxY - out.height)
        return out
    }

    private static func safe(_ aspect: CGFloat) -> CGFloat { aspect.isFinite && aspect > 0.1 ? aspect : 16.0 / 9.0 }
}
