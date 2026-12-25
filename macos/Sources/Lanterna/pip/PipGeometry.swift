import CoreGraphics
import LanternaCore

/// Where the Picture-in-Picture window sits and how big it is, by the core's rules (shared with Windows and Linux:
/// the video's shape, the minimum width, at most 80 % of the screen's height). AppKit coordinates: the origin is the
/// bottom left, y grows upwards.
enum PipGeometry {
    /// A window frame `width` wide whose picture has the given aspect (width / height), at least the minimum wide.
    static func size(width: CGFloat, aspect: CGFloat, maxHeight: CGFloat? = nil) -> CGSize {
        CGSize(pipWindowSize(width: Double(width), aspect: Double(aspect), minWidth: Double(Theme.pipMinW), maxHeight: maxHeight.map { Double($0) }))
    }

    /// The shape of the window: the forced aspect, else the video's; 16:9 when the picture fills any shape (360) or
    /// nothing is known.
    static func aspect(forced: CGFloat?, locked: Bool, video: CGSize?) -> CGFloat {
        guard locked else { return 16.0 / 9.0 }
        if let forced, forced > 0 { return forced }
        guard let video, video.height > 0 else { return 16.0 / 9.0 }
        return video.width / video.height
    }

    /// The narrowest the window can get, still with the video's shape.
    static func minimumSize(aspect: CGFloat) -> CGSize {
        size(width: Theme.pipMinW, aspect: aspect)
    }

    /// First opening: the bottom right corner of the screen's usable area, `margin` from both edges.
    static func cornerFrame(in visible: CGRect, aspect: CGFloat, width: CGFloat = Theme.pipW, margin: CGFloat = Theme.pipMargin) -> CGRect {
        CGRect(
            pipCornerFrame(
                visible: GeoFrame(visible), aspect: Double(aspect), width: Double(width), margin: Double(margin),
                minWidth: Double(Theme.pipMinW)))
    }

    /// The window keeps its width and its bottom right corner while the height follows a new video shape.
    static func refit(_ frame: CGRect, aspect: CGFloat, in visible: CGRect) -> CGRect {
        CGRect(pipRefitFrame(frame: GeoFrame(frame), aspect: Double(aspect), visible: GeoFrame(visible), minWidth: Double(Theme.pipMinW)))
    }

    /// Opening again in the same session: where the window was left, if it is still on a screen,
    /// otherwise the corner of `fallback`.
    static func reopenFrame(last: CGRect?, aspect: CGFloat, screens: [CGRect], fallback: CGRect) -> CGRect {
        guard let last, let screen = screens.first(where: { $0.intersects(last) }) else {
            return cornerFrame(in: fallback, aspect: aspect)
        }
        return refit(last, aspect: aspect, in: screen)
    }
}
