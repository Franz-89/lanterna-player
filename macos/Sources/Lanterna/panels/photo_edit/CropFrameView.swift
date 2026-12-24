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
    /// Gives the keyboard to the frame.
    var onFocus: (() -> Void)?

    override var isFlipped: Bool { true }

    init(frame: NSRect, crop: EditorCropFrame, focusVisible: Bool) {
        frameShown = crop
        self.focusVisible = focusVisible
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
        screenFrame(of: PhotoEditGeometry.points(frameShown.rect, scale: scale))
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
        let hairline = Theme.hairline(scale: scale)
        let inner = PhotoEditGeometry.points(frameShown.rect, scale: scale)
        ctx.setFillColor(look.outside.cgColor)
        for part in PhotoEditGeometry.outside(size: bounds.size, frame: inner) where part.width > 0 && part.height > 0 { ctx.fill(part) }

        let focused = frameShown.focused && focusVisible
        let line = focused ? look.focus : look.line
        if frameShown.dragged || focused {
            for third in frameShown.thirds {
                let from = PhotoEditGeometry.point(third.x1, third.y1, scale: scale)
                let to = PhotoEditGeometry.point(third.x2, third.y2, scale: scale)
                stroke(ctx, from, to, width: 2 * hairline, look.edge.faded(0.6))
                stroke(ctx, from, to, width: hairline, look.line.faded(0.75))
            }
        }
        let thick = look.thick
        let whole = PhotoEditGeometry.wholeAtTheBorder(inner, size: bounds.size, by: thick)
        PanelPaint.stroke(ctx, whole.insetBy(dx: -thick, dy: -thick), radius: 0, width: thick, look.edge)
        PanelPaint.stroke(ctx, whole, radius: 0, width: thick, line)
        for (width, color) in [(thick * 2 + 2.5, look.edge), (thick * 2, line)] {
            for arm in PhotoEditGeometry.handleArms(whole, width: width) { stroke(ctx, arm.from, arm.to, width: width, color) }
        }
    }

    private func stroke(_ ctx: CGContext, _ from: CGPoint, _ to: CGPoint, width: CGFloat, _ color: NSColor) {
        ctx.setStrokeColor(color.cgColor)
        ctx.setLineWidth(width)
        ctx.setLineCap(.butt)
        ctx.move(to: from)
        ctx.addLine(to: to)
        ctx.strokePath()
    }
}
