import AppKit
import LanternaCore

/// The 360 orientation sphere: a round glass widget at the top right of the video showing the three world
/// axes as the viewer sees them (X right in red, Y up in green, Z the front of the video in blue). The world
/// is turned by the current view, so the centre of the disc is where the video looks. Clicking it resets
/// the view. The drawing follows `windows/src/view360/orient_sphere.rs`; the numbers are in `OrientGeometry`.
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
        Strings.compassValue(heading: Look360.headingDegrees(view.yaw), fov: Look360.fovDegrees(view.fov))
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

    override func mouseDown(with event: NSEvent) {}

    override func mouseUp(with event: NSEvent) {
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

/// The drawing of the sphere: silhouette, horizon and meridian rings, the three axes and the front letter.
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

    private static let red = NSColor(srgbRed: 1.0, green: 0.40, blue: 0.40, alpha: 1)
    private static let green = NSColor(srgbRed: 0.42, green: 0.88, blue: 0.48, alpha: 1)
    private static let blue = NSColor(srgbRed: 0.42, green: 0.66, blue: 1.0, alpha: 1)

    private struct Arm {
        var end: SeenVector
        var colour: NSColor
        var positive: Bool
        var isFront: Bool
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let state, let context = NSGraphicsContext.current?.cgContext else { return }
        let d = bounds.width, mid = d / 2
        // The content stays inside the round glass.
        context.addEllipse(in: bounds)
        context.clip()
        if hovered {
            context.setFillColor(Theme.hoverBg.cgColor)
            context.fillEllipse(in: CGRect(x: 1.5, y: 1.5, width: d - 3, height: d - 3))
        }
        // a soft light from the upper left, so the disc reads as a ball
        let glow = [NSColor.white.withAlphaComponent(0.10).cgColor, NSColor.white.withAlphaComponent(0).cgColor] as CFArray
        if let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: glow, locations: [0, 1]) {
            context.drawRadialGradient(
                gradient, startCenter: CGPoint(x: mid * 0.78, y: mid * 0.74), startRadius: 0,
                endCenter: CGPoint(x: mid * 0.78, y: mid * 0.74), endRadius: mid * 1.15, options: [])
        }
        let radius = mid * 0.70
        func project(_ v: [Double]) -> SeenVector { OrientGeometry.project(yaw: state.yaw, pitch: state.pitch, roll: state.roll, v) }
        func at(_ s: SeenVector) -> CGPoint { CGPoint(x: mid + CGFloat(s.x) * radius, y: mid - CGFloat(s.y) * radius) }
        func line(_ a: CGPoint, _ b: CGPoint, _ width: CGFloat, _ colour: NSColor) {
            context.setStrokeColor(colour.cgColor)
            context.setLineWidth(width)
            context.move(to: a)
            context.addLine(to: b)
            context.strokePath()
        }
        let edge = NSColor.white
        // silhouette of the sphere
        let rim = 72
        for i in 0..<rim {
            let a = Double(i) / Double(rim) * 2 * .pi, b = Double(i + 1) / Double(rim) * 2 * .pi
            line(
                CGPoint(x: mid + CGFloat(cos(a)) * radius, y: mid - CGFloat(sin(a)) * radius),
                CGPoint(x: mid + CGFloat(cos(b)) * radius, y: mid - CGFloat(sin(b)) * radius), 1.0, edge.withAlphaComponent(0.20))
        }
        // great circles: the horizon (equator) and one meridian through the front and the top
        func circle(_ point: (Double) -> [Double]) -> [(SeenVector, SeenVector)] {
            let n = 72
            let points = (0...n).map { project(point(Double($0) / Double(n) * 2 * .pi)) }
            return (0..<n).map { (points[$0], points[$0 + 1]) }
        }
        let horizon = circle { [cos($0), 0, sin($0)] }
        let meridian = circle { [0, sin($0), cos($0)] }
        func ring(_ segments: [(SeenVector, SeenVector)], front: Bool, width: CGFloat, alpha: CGFloat) {
            for (i, (a, b)) in segments.enumerated() {
                let ahead = (a.z + b.z) * 0.5 >= 0
                if ahead != front { continue }
                // the far half is dashed
                if !front && i % 2 == 1 { continue }
                line(at(a), at(b), width, edge.withAlphaComponent(alpha))
            }
        }
        var arms: [Arm] = []
        for (axis, colour) in [(OrientGeometry.axisX, Self.red), (OrientGeometry.axisY, Self.green), (OrientGeometry.axisZ, Self.blue)] {
            arms.append(Arm(end: project(axis), colour: colour, positive: true, isFront: colour == Self.blue))
            arms.append(Arm(end: project(axis.map { -$0 }), colour: colour, positive: false, isFront: false))
        }
        arms.sort { $0.end.z < $1.end.z }
        let centre = CGPoint(x: mid, y: mid)
        var frontTip: (point: CGPoint, alpha: CGFloat)?
        func drawArm(_ arm: Arm) {
            // 0 far .. 1 near
            let near = CGFloat(min(max(arm.end.z * 0.5 + 0.5, 0), 1))
            let alpha = 0.55 + 0.45 * near
            if arm.positive {
                let tip = at(arm.end)
                line(centre, tip, 1.7, arm.colour.withAlphaComponent(alpha))
                let r = 2.0 + 0.9 * near
                context.setFillColor(arm.colour.withAlphaComponent(alpha).cgColor)
                context.fillEllipse(in: CGRect(x: tip.x - r, y: tip.y - r, width: 2 * r, height: 2 * r))
                if arm.isFront { frontTip = (tip, alpha) }
            } else {
                // negative ends are short faint stubs
                let stub = SeenVector(x: arm.end.x * 0.34, y: arm.end.y * 0.34, z: arm.end.z)
                line(centre, at(stub), 1.2, arm.colour.withAlphaComponent(0.34 * alpha))
            }
        }
        // depth order: the far half of the sphere (rings, then arms) first, the near half over it
        ring(meridian, front: false, width: 1.0, alpha: 0.16)
        ring(horizon, front: false, width: 1.0, alpha: 0.30)
        for arm in arms where arm.end.z < 0 { drawArm(arm) }
        ring(meridian, front: true, width: 1.0, alpha: 0.26)
        ring(horizon, front: true, width: 1.2, alpha: 0.48)
        for arm in arms where arm.end.z >= 0 { drawArm(arm) }

        // the front letter stays next to the forward tip so that the front is always identifiable
        if let (tip, alpha) = frontTip {
            let dx = tip.x - mid, dy = tip.y - mid
            let length = hypot(dx, dy)
            let (ux, uy) = length > 4 ? (dx / length, dy / length) : (0.7, -0.7)
            let off: CGFloat = 7.5
            var lx = tip.x + ux * off, ly = tip.y + uy * off
            let limit = mid - 8
            let ox = lx - mid, oy = ly - mid
            let l = hypot(ox, oy)
            if l > limit { lx = mid + ox / l * limit; ly = mid + oy / l * limit }
            let letter = NSAttributedString(
                string: Strings.text(.compassNorth),
                attributes: [.font: Theme.compassFont, .foregroundColor: Self.blue.withAlphaComponent(max(alpha, 0.65))])
            let size = letter.size()
            letter.draw(at: CGPoint(x: lx - size.width / 2, y: ly - size.height / 2))
        }
        // where the view points
        context.setFillColor(Theme.text.cgColor)
        context.fillEllipse(in: CGRect(x: mid - 1.5, y: mid - 1.5, width: 3, height: 3))
    }
}
