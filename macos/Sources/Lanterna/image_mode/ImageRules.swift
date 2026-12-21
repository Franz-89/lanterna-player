import CoreGraphics
import LanternaCore

/// The small rules of image mode that need no AppKit state: how far a key or the wheel zooms, where the pointer is
/// for the core, what the message says and whether a new picture resizes the window. The core owns the zoom
/// limits, the fit and the pan; the app only says how much and where.
enum ImageRules {
    /// A zoom key (+, −, ⌘+, ⌘−) zooms by this factor around the middle of the picture area.
    static let keyZoomFactor = 1.25
    /// One notch of a wheel zooms by this factor around the pointer.
    static let wheelNotchFactor = 1.2
    /// Points of a smooth (trackpad) scroll that count as one notch of a wheel.
    static let pointsPerNotch: CGFloat = 24

    /// The zoom factor of a wheel turn of `notches` (positive zooms in): one notch is `wheelNotchFactor`, and a
    /// fraction of a notch (a smooth scroll) zooms in proportion.
    static func wheelFactor(notches: Double) -> Double { pow(wheelNotchFactor, notches) }

    /// The factor of a smooth scroll of `points` upward.
    static func wheelFactor(points: CGFloat) -> Double { wheelFactor(notches: Double(points / pointsPerNotch)) }

    /// The factor of `steps` presses of a zoom key.
    static func keyFactor(steps: Int) -> Double { pow(keyZoomFactor, Double(steps)) }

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
        if view.fit { return Strings.text(.zoomFit) }
        return Strings.format(.osdZoom, ["percent": String(max(Int((view.scale * 100).rounded()), 1))])
    }

    /// Whether a loaded file resizes the window to its shape: not from one picture to the next, which keeps the
    /// window the way the user has it.
    static func shouldFitWindow(opening: MediaKind, previous: MediaKind?) -> Bool {
        !(opening == .image && previous == .image)
    }
}
