import CoreGraphics
import LanternaCore

/// The small rules of image mode that need AppKit units: where the pointer is for the core and how many points of a
/// smooth scroll make a notch. The core owns how far a key or the wheel zooms, the zoom limits, the fit, the pan and
/// the message; the app only says how much and where.
enum ImageRules {
    /// Points of a smooth (trackpad) scroll that count as one notch of a wheel.
    static let pointsPerNotch: CGFloat = 24

    /// The factor of a smooth scroll of `points` upward.
    static func wheelFactor(points: CGFloat) -> Double { imageWheelZoomFactor(notches: Double(points / pointsPerNotch)) }

    /// A point of a view, as the core wants it: physical pixels from the top left of the view. `point` is in the
    /// view's own units (points) with the origin where `flipped` says: the top left when flipped, else the bottom left.
    static func physicalPoint(_ point: CGPoint, height: CGFloat, flipped: Bool, backingScale: CGFloat) -> ImagePoint {
        ImagePoint(x: Double(point.x * backingScale), y: Double((flipped ? point.y : height - point.y) * backingScale))
    }

    /// A move of the pointer, as the core wants a pan: physical pixels, down positive. `delta` is in points with the
    /// y axis pointing up when `flipped` is false.
    static func physicalDelta(_ delta: CGSize, flipped: Bool, backingScale: CGFloat) -> (dx: Double, dy: Double) {
        (Double(delta.width * backingScale), Double((flipped ? delta.height : -delta.height) * backingScale))
    }

    /// The message of a zoom: "Fit", or the scale as a percentage (at least 1).
    static func zoomText(_ view: ImageViewState) -> String {
        guard let percent = imageZoomPercent(fit: view.fit, scale: view.scale) else { return Strings.text(.zoomFit) }
        return Strings.format(.osdZoom, ["percent": String(percent)])
    }
}
