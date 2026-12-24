import AppKit
import LanternaCore

/// The crop frame over the picture: what is cut away in the dark, the frame with its handles, and the lines at the
/// thirds while it is dragged. It lies on the picture and lets the pointer through: the editor takes hold of the frame.
/// For assistive technology it is one element, which the arrow keys move and resize.
final class CropFrameView: NSView {
    /// The colours and the thickness of the frame.
    struct Look {
        var outside: NSColor
        var line: NSColor
        var edge: NSColor
        var focus: NSColor
        var thick: CGFloat

        static let plain = Look(
            outside: NSColor.black.withAlphaComponent(0.58), line: NSColor.white.withAlphaComponent(0.96),
            edge: NSColor.black.withAlphaComponent(0.55), focus: Theme.focusRing, thick: 1.5)
        /// The one for "Increase contrast" in the system settings.
        static let strong = Look(
            outside: NSColor.black.withAlphaComponent(0.8), line: .white, edge: .black, focus: Theme.focusRing.withAlphaComponent(1),
            thick: 3)

        static var now: Look { NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? strong : plain }
    }

    private(set) var frameShown: EditorCropFrame
    private var focusVisible: Bool
    /// The shapes of the frame on a surface of a size, on a screen of a scale, with lines of a thickness.
    private let shape: (CGSize, CGFloat, CGFloat) -> EditorCropShape?
    /// Gives the keyboard to the frame.
    var onFocus: (() -> Void)?

    override var isFlipped: Bool { true }

    init(frame: NSRect, crop: EditorCropFrame, focusVisible: Bool, shape: @escaping (CGSize, CGFloat, CGFloat) -> EditorCropShape?) {
        frameShown = crop
        self.focusVisible = focusVisible
        self.shape = shape
        super.init(frame: frame)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        describe()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func show(_ crop: EditorCropFrame, focusVisible: Bool) {
        guard crop != frameShown || focusVisible != self.focusVisible else { return }
        let before = frameShown
        frameShown = crop
        self.focusVisible = focusVisible
        needsDisplay = true
        describe()
        if before.value != crop.value { NSAccessibility.post(element: self, notification: .valueChanged) }
        if crop.focused, !before.focused { NSAccessibility.post(element: self, notification: .focusedUIElementChanged) }
    }

    // MARK: Accessibility

    private func describe() {
        setAccessibilityLabel(frameShown.name)
        setAccessibilityValue(frameShown.value)
        super.setAccessibilityFocused(frameShown.focused)
    }

    private var scale: CGFloat { window?.backingScaleFactor ?? 2 }

    override func accessibilityFrame() -> NSRect {
        // On whole pixels, like what is painted.
        let pixels = frameShown.rect
        func point(_ value: Double) -> CGFloat { CGFloat(value.rounded()) / scale }
        let x = point(pixels.x), y = point(pixels.y)
        return screenFrame(
            of: CGRect(x: x, y: y, width: point(pixels.x + pixels.width) - x, height: point(pixels.y + pixels.height) - y))
    }

    override func setAccessibilityFocused(_ accessibilityFocused: Bool) {
        if accessibilityFocused { onFocus?() }
    }

    // MARK: Drawing

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let look = Look.now
        guard let shape = shape(bounds.size, scale, look.thick) else { return }
        let hairline = Theme.hairline(scale: scale)
        ctx.setFillColor(look.outside.cgColor)
        for part in shape.outside where part.width > 0 && part.height > 0 { ctx.fill(CGRect(part)) }

        let focused = frameShown.focused && focusVisible
        let line = focused ? look.focus : look.line
        if frameShown.dragged || focused {
            for third in shape.thirds {
                stroke(ctx, third, width: 2 * hairline, look.edge.faded(0.6))
                stroke(ctx, third, width: hairline, look.line.faded(0.75))
            }
        }
        let thick = look.thick
        let whole = CGRect(shape.frame)
        PanelPaint.stroke(ctx, whole.insetBy(dx: -thick, dy: -thick), radius: 0, width: thick, look.edge)
        PanelPaint.stroke(ctx, whole, radius: 0, width: thick, line)
        for (arms, color) in zip(shape.arms, [look.edge, line]) {
            for arm in arms.lines { stroke(ctx, arm, width: CGFloat(arms.width), color) }
        }
    }

    private func stroke(_ ctx: CGContext, _ line: EditorLine, width: CGFloat, _ color: NSColor) {
        ctx.setStrokeColor(color.cgColor)
        ctx.setLineWidth(width)
        ctx.setLineCap(.butt)
        ctx.move(to: CGPoint(x: line.x1, y: line.y1))
        ctx.addLine(to: CGPoint(x: line.x2, y: line.y2))
        ctx.strokePath()
    }
}
