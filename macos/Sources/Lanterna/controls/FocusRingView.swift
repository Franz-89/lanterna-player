import AppKit

/// The keyboard focus ring over a bar control: a dark outline with the amber ring inside it, 3 points outside the
/// control (`Canvas::focus` on Windows). It never takes the pointer and is not an accessibility element.
final class FocusRingView: NSView {
    /// How far the ring's outer edge reaches beyond the rectangle it surrounds.
    static let reach: CGFloat = 6
    private var target = CGRect.zero
    private var radius: CGFloat = 0

    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        isHidden = true
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Surrounds `rect` (in the superview's coordinates) with corners of `radius`, or hides when `nil`.
    func show(around rect: CGRect?, radius: CGFloat = 0) {
        guard let rect else {
            isHidden = true
            return
        }
        target = rect
        self.radius = radius
        frame = rect.insetBy(dx: -Self.reach, dy: -Self.reach)
        isHidden = false
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        PanelPaint.focus(ctx, bounds.insetBy(dx: Self.reach, dy: Self.reach), radius: radius)
    }
}
