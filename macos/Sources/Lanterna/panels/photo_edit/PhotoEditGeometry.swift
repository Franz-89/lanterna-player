import CoreGraphics
import LanternaCore

/// Where the parts of the photo editor go: the picture beside the panel, the crop frame over it, and the name of an
/// icon in the panel. Points with the origin at the top left, unless said otherwise.
enum PhotoEditGeometry {
    /// Least width of the picture beside the panel. In a narrower window the panel covers the picture.
    static let pictureMinW: CGFloat = 240
    /// Length of the arms of a handle of the crop frame.
    static let arm: CGFloat = 18
    static let tipH: CGFloat = 28
    static let tipPad: CGFloat = 10

    /// Width of the picture in a window `windowWidth` wide while the editor is open.
    static func pictureWidth(windowWidth: CGFloat) -> CGFloat {
        // As far from the panel as the panel is from the window, so that the frame can be taken hold of there.
        let left = windowWidth - Theme.settingsW - 2 * Theme.settingsInset
        return left >= pictureMinW ? left.rounded() : windowWidth
    }

    /// `rect`, in pixels of a screen of `scale`, in points and on whole pixels, so that nothing of the frame is
    /// blurred.
    static func points(_ rect: LayoutRect, scale: CGFloat) -> CGRect {
        let from = point(rect.x, rect.y, scale: scale)
        let to = point(rect.x + rect.width, rect.y + rect.height, scale: scale)
        return CGRect(x: from.x, y: from.y, width: to.x - from.x, height: to.y - from.y)
    }

    static func point(_ x: Double, _ y: Double, scale: CGFloat) -> CGPoint {
        CGPoint(x: CGFloat(x.rounded()) / scale, y: CGFloat(y.rounded()) / scale)
    }

    /// What of a surface of `size` is outside `frame`: above, below, left, right.
    static func outside(size: CGSize, frame: CGRect) -> [CGRect] {
        func within(_ value: CGFloat, _ low: CGFloat, _ high: CGFloat) -> CGFloat { min(max(value, low), high) }
        let x1 = within(frame.minX, 0, size.width), y1 = within(frame.minY, 0, size.height)
        let x2 = within(frame.maxX, x1, size.width), y2 = within(frame.maxY, y1, size.height)
        return [
            CGRect(x: 0, y: 0, width: size.width, height: y1),
            CGRect(x: 0, y: y2, width: size.width, height: size.height - y2),
            CGRect(x: 0, y: y1, width: x1, height: y2 - y1),
            CGRect(x: x2, y: y1, width: size.width - x2, height: y2 - y1),
        ]
    }

    /// The frame around the whole picture lies on the border of the picture's view: it is drawn far enough inside
    /// (`by`) for its handles to show whole.
    static func wholeAtTheBorder(_ frame: CGRect, size: CGSize, by: CGFloat) -> CGRect {
        func inside(_ at: CGFloat, _ end: CGFloat) -> CGFloat {
            if abs(at) < by { return by }
            return abs(end - at) < by ? end - by : at
        }
        let x = inside(frame.minX, size.width), right = inside(frame.maxX, size.width)
        let y = inside(frame.minY, size.height), bottom = inside(frame.maxY, size.height)
        return CGRect(x: x, y: y, width: right - x, height: bottom - y)
    }

    /// The strokes of the handles, `width` thick: two at each corner, one in the middle of each edge.
    static func handleArms(_ frame: CGRect, width: CGFloat) -> [(from: CGPoint, to: CGPoint)] {
        let length = min(arm, min(frame.width, frame.height) / 3)
        // Reaches the outer side of the other arm, so that the corner is full.
        let over = width / 2
        var arms: [(from: CGPoint, to: CGPoint)] = []
        let columns: [(CGFloat, CGFloat)] = [(frame.minX, 1), (frame.maxX, -1)]
        let rows: [(CGFloat, CGFloat)] = [(frame.minY, 1), (frame.maxY, -1)]
        for (x, dx) in columns {
            for (y, dy) in rows {
                arms.append((CGPoint(x: x - dx * over, y: y), CGPoint(x: x + dx * length, y: y)))
                arms.append((CGPoint(x: x, y: y - dy * over), CGPoint(x: x, y: y + dy * length)))
            }
            arms.append((CGPoint(x: x, y: frame.midY - length / 2), CGPoint(x: x, y: frame.midY + length / 2)))
        }
        for (y, _) in rows {
            arms.append((CGPoint(x: frame.midX - length / 2, y: y), CGPoint(x: frame.midX + length / 2, y: y)))
        }
        return arms
    }

    /// Where the name of a part that does not show it goes, `width` wide: above the part or below it, in the panel.
    static func tipRect(part: CGRect, width: CGFloat) -> CGRect {
        let inset = Theme.settingsInset
        let x = min(max(part.midX - width / 2, inset), max(Theme.settingsW - inset - width, inset))
        let above = part.minY - tipH - 6
        return CGRect(x: x, y: above >= inset ? above : part.maxY + 6, width: width, height: tipH)
    }
}
