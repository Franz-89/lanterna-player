import AppKit

/// Sizes, durations and colours in one place.
enum Theme {
    /// Fraction of the screen's visible frame the window takes when the video size is known.
    static let initialWindowFraction: CGFloat = 0.7
    static let minimumContentSize = NSSize(width: 320, height: 180)
    /// Size of the window before any video is known.
    static let emptyContentSize = NSSize(width: 960, height: 540)
    static let background = NSColor.black
}
