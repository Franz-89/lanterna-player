import CoreGraphics

/// Scrolling keys of a panel besides the arrows: lines, pages, and the two ends.
enum PanelScrollKey: Equatable {
    case line(Int), page(Int), home, end
}

/// The scroll arithmetic the side panels share. Offsets run from 0 to the panel's maximum scroll.
enum PanelScroll {
    static func clamped(_ offset: CGFloat, maximum: CGFloat) -> CGFloat {
        min(max(offset, 0), maximum)
    }

    /// The offset after a key: a line is `line` points, a page the viewport less one line (at least one line).
    static func position(after key: PanelScrollKey, from offset: CGFloat, maximum: CGFloat, viewport: CGFloat, line: CGFloat) -> CGFloat {
        switch key {
        case .line(let d): clamped(offset + CGFloat(d) * line, maximum: maximum)
        case .page(let d): clamped(offset + CGFloat(d) * max(viewport - line, line), maximum: maximum)
        case .home: 0
        case .end: maximum
        }
    }
}
