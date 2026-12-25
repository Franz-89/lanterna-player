import AppKit
import LanternaCore

/// The 360 orientation sphere: a round glass widget at the top right of the video showing the three world
/// axes as the viewer sees them (X right in red, Y up in green, Z the front of the video in blue). The world
/// is turned by the current view and seen from outside along the line of sight. Clicking it resets
/// the view. The shapes and their order are the core's (`orientPlan`); this view only paints them.
///
/// The glass is a retained layer painted once; only the content is redrawn, and only when the view
/// changed, the pointer entered or left, or the controls fade back in.
final class OrientSphereView: NSView {
    var onClick: (() -> Void)?

    private let glass = GlassLayer(tint: Theme.floatingGlass)
    private let content = OrientContent()
    private var tracking: NSTrackingArea?
    private(set) var hovered = false
    private var lastSpoken = ""

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: OrientGeometry.size, height: OrientGeometry.size))
        wantsLayer = true
        layer?.addSublayer(glass)
        content.frame = bounds
        addSubview(content)
        isHidden = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(Strings.resetView)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// The interface language changed: the name and the spoken heading are said again in the new language.
    func refreshLanguage() {
        setAccessibilityLabel(Strings.resetView)
        if let state = content.state {
            lastSpoken = Self.spoken(state)
            setAccessibilityValue(lastSpoken)
        }
        content.needsDisplay = true
    }

    private static func spoken(_ view: ViewState) -> String {
        Strings.compassValue(heading: Int(lookHeadingDegrees(yaw: view.yaw)), fov: Int(lookFovDegrees(fov: view.fov)))
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions { glass.frame = bounds }
        content.frame = bounds
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    /// Updates the sphere with the view, or `nil` for flat video (the sphere hides). Returns whether anything changed.
    @discardableResult
    func update(_ state: ViewState?) -> Bool {
        guard let state else {
            let changed = !isHidden
            isHidden = true
            content.state = nil
            setHovered(false)
            return changed
        }
        isHidden = false
        let spoken = Self.spoken(state)
        if spoken != lastSpoken {
            lastSpoken = spoken
            setAccessibilityValue(spoken)
        }
        return content.set(state)
    }

    /// The controls' fade: while they are out of sight the content only records what it should show.
    func setControlsShown(_ shown: Bool) { content.visible = shown }

    // MARK: Pointer

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, OrientGeometry.contains(convert(point, from: superview), diameter: bounds.width) else { return nil }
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
        content.hovered = value
    }

    /// The button is down on the sphere: the controls stay until it is let go.
    private(set) var isPressed = false
    /// The press ended.
    var onPressEnded: (() -> Void)?

    override func mouseDown(with event: NSEvent) { isPressed = true }

    override func mouseUp(with event: NSEvent) {
        isPressed = false
        defer { onPressEnded?() }
        if OrientGeometry.contains(convert(event.locationInWindow, from: nil), diameter: bounds.width) { onClick?() }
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

/// The painting of the sphere's shapes (silhouette, rings, axes, front letter), clipped to the round glass.
private final class OrientContent: NSView {
    var state: ViewState? {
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

    /// Sets the view; whether it differs enough to be seen.
    func set(_ new: ViewState) -> Bool {
        if let old = state, abs(old.yaw - new.yaw) < 0.05, abs(old.pitch - new.pitch) < 0.05, abs(old.roll - new.roll) < 0.05 {
            return false
        }
        state = new
        return true
    }

    private func dirty() {
        if visible { needsDisplay = true } else { stale = true }
    }

    private static func colour(_ ink: OrientInk, _ alpha: Float) -> NSColor {
        switch ink {
        case .rgb(let r, let g, let b): NSColor(srgbRed: CGFloat(r), green: CGFloat(g), blue: CGFloat(b), alpha: CGFloat(alpha))
        case .text: Theme.text
        case .hoverBg: Theme.hoverBg
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let state, let context = NSGraphicsContext.current?.cgContext else { return }
        // The content stays inside the round glass.
        context.addEllipse(in: bounds)
        context.clip()
        for shape in orientPlan(yaw: state.yaw, pitch: state.pitch, roll: state.roll, diameter: Float(bounds.width), hot: hovered) {
            switch shape {
            case .glow(let cx, let cy, let r, let alpha):
                let colours = [NSColor.white.withAlphaComponent(CGFloat(alpha)).cgColor, NSColor.white.withAlphaComponent(0).cgColor] as CFArray
                if let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colours, locations: [0, 1]) {
                    let centre = CGPoint(x: CGFloat(cx), y: CGFloat(cy))
                    context.drawRadialGradient(gradient, startCenter: centre, startRadius: 0, endCenter: centre, endRadius: CGFloat(r), options: [])
                }
            case .disc(let cx, let cy, let r, let ink, let alpha):
                context.setFillColor(Self.colour(ink, alpha).cgColor)
                let (x, y, radius) = (CGFloat(cx), CGFloat(cy), CGFloat(r))
                context.fillEllipse(in: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
            case .line(let ax, let ay, let bx, let by, let width, let ink, let alpha):
                context.setStrokeColor(Self.colour(ink, alpha).cgColor)
                context.setLineWidth(CGFloat(width))
                context.move(to: CGPoint(x: CGFloat(ax), y: CGFloat(ay)))
                context.addLine(to: CGPoint(x: CGFloat(bx), y: CGFloat(by)))
                context.strokePath()
            case .letter(let x, let y, let ink, let alpha):
                let letter = NSAttributedString(
                    string: Strings.text(.compassNorth),
                    attributes: [.font: Theme.compassFont, .foregroundColor: Self.colour(ink, alpha)])
                let size = letter.size()
                letter.draw(at: CGPoint(x: CGFloat(x) - size.width / 2, y: CGFloat(y) - size.height / 2))
            }
        }
    }
}
