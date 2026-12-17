import AppKit

/// The 360 compass: a round glass widget at the top right of the video showing where the view points.
/// The dial turns opposite to the heading so that the direction being looked at is always at the top;
/// the wedge is the field of view. Clicking it resets the view. Geometry is in `CompassGeometry`
/// (`windows/src/ui/compass.rs` on Windows).
///
/// The glass is a retained layer painted once; only the dial inside is redrawn, and only when the
/// heading or the field of view changed, the pointer entered or left, or the controls fade back in.
final class CompassView: NSView {
    var onClick: (() -> Void)?

    private let glass = GlassLayer(tint: Theme.floatingGlass)
    private let dial = CompassDial()
    private var tracking: NSTrackingArea?
    private(set) var hovered = false

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: CompassGeometry.size, height: CompassGeometry.size))
        wantsLayer = true
        layer?.addSublayer(glass)
        dial.frame = bounds
        addSubview(dial)
        isHidden = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(Strings.resetView)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// The interface language changed: the name and the spoken heading are said again in the new language.
    func refreshLanguage() {
        setAccessibilityLabel(Strings.resetView)
        if let state = dial.state {
            setAccessibilityValue(
                Strings.compassValue(heading: Look360.headingDegrees(state.yaw), fov: Look360.fovDegrees(state.fov)))
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions { glass.frame = bounds }
        dial.frame = bounds
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    /// Updates the dial: the heading and the field of view, or `nil` for flat video (the compass hides).
    /// Returns whether anything changed.
    @discardableResult
    func update(_ state: (yaw: Double, fov: Double)?) -> Bool {
        guard let state else {
            let changed = !isHidden
            isHidden = true
            dial.state = nil
            setHovered(false)
            return changed
        }
        isHidden = false
        setAccessibilityValue(
            Strings.compassValue(heading: Look360.headingDegrees(state.yaw), fov: Look360.fovDegrees(state.fov)))
        return dial.set(state)
    }

    /// The controls' fade: while they are out of sight the dial only records what it should show.
    func setControlsShown(_ shown: Bool) { dial.visible = shown }

    // MARK: Pointer

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, CompassGeometry.contains(convert(point, from: superview), diameter: bounds.width) else { return nil }
        return self
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) { setHovered(true) }
    override func mouseExited(with event: NSEvent) { setHovered(false) }

    private func setHovered(_ value: Bool) {
        guard hovered != value else { return }
        hovered = value
        dial.hovered = value
    }

    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
        if CompassGeometry.contains(convert(event.locationInWindow, from: nil), diameter: bounds.width) { onClick?() }
    }

    override func accessibilityChildren() -> [Any]? { [] }

    /// Called when assistive technology puts its focus here, so the owner can show the controls.
    var onAccessibilityFocus: (() -> Void)?

    override func setAccessibilityFocused(_ focused: Bool) {
        super.setAccessibilityFocused(focused)
        if focused { onAccessibilityFocus?() }
    }

    override func accessibilityPerformPress() -> Bool {
        onClick?()
        return true
    }
}

/// The content of the compass: wedge, ticks, letters and centre dot, drawn with Core Graphics.
private final class CompassDial: NSView {
    var state: (yaw: Double, fov: Double)? {
        didSet { dirty() }
    }
    var hovered = false {
        didSet { if oldValue != hovered { dirty() } }
    }
    /// Whether the controls are on screen; redraws wait until they are.
    var visible = false {
        didSet { if visible, stale { stale = false; needsDisplay = true } }
    }
    private var stale = false

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Sets the heading and field of view; whether they differ enough to be seen.
    func set(_ new: (yaw: Double, fov: Double)) -> Bool {
        if let old = state, abs(old.yaw - new.yaw) < 0.05, abs(old.fov - new.fov) < 0.05 { return false }
        state = new
        return true
    }

    private func dirty() {
        if visible { needsDisplay = true } else { stale = true }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let state, let context = NSGraphicsContext.current?.cgContext else { return }
        let d = bounds.width, mid = d / 2, r = mid
        let center = CGPoint(x: mid, y: mid)
        if hovered {
            context.setFillColor(Theme.hoverBg.cgColor)
            context.fillEllipse(in: CGRect(x: 1.5, y: 1.5, width: d - 3, height: d - 3))
        }
        // Field of view wedge, always pointing up.
        let wedge = CompassGeometry.wedge(diameter: d, fov: state.fov)
        context.setFillColor(Theme.warm.withAlphaComponent(0.30).cgColor)
        context.addLines(between: wedge)
        context.closePath()
        context.fillPath()
        context.setStrokeColor(Theme.warm.withAlphaComponent(0.85).cgColor)
        context.setLineWidth(1.2)
        context.addLines(between: [center, wedge[1]])
        context.addLines(between: [center, wedge[wedge.count - 1]])
        context.strokePath()
        // Ticks every 30 degrees between the letters.
        context.setStrokeColor(NSColor.white.withAlphaComponent(0.42).cgColor)
        for bearing in CompassGeometry.tickBearings(yaw: state.yaw) {
            context.addLines(between: [
                CompassGeometry.point(center: center, bearing: bearing, radius: r * 0.80),
                CompassGeometry.point(center: center, bearing: bearing, radius: r * 0.92),
            ])
        }
        context.strokePath()
        // Letters stay upright; only their places turn.
        for (letter, point, isNorth) in CompassGeometry.letterPositions(diameter: d, yaw: state.yaw) {
            let text = NSAttributedString(
                string: letter, attributes: [.font: Theme.compassFont, .foregroundColor: isNorth ? Theme.warm : Theme.text])
            let size = text.size()
            text.draw(at: CGPoint(x: point.x - size.width / 2, y: point.y - size.height / 2))
        }
        context.setFillColor(Theme.text.cgColor)
        context.fillEllipse(in: CGRect(x: mid - 2, y: mid - 2, width: 4, height: 4))
    }
}
