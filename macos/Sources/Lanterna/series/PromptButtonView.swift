import AppKit
import QuartzCore

/// One of the two amber buttons over the video: "Skip intro" (and its siblings) and "Next episode". The button is
/// 40 points tall and drawn in the honey face of the empty state's button. The skip button can carry a second line
/// (the seconds left before an automatic skip, or what was skipped); the next-episode button fills from left to
/// right as its countdown runs. The view is a little larger than the button so that the focus ring fits.
final class PromptButtonView: NSView {
    enum Role { case skip, next }

    let role: Role
    var onPress: (() -> Void)?
    /// The pointer entered or left the button, or the button went away under it.
    var onHover: ((Bool) -> Void)?

    private(set) var label = ""
    private(set) var message: String?
    private(set) var countdown: CountdownClock?
    private(set) var isHot = false
    private(set) var isPressed = false
    var isFocused = false { didSet { if oldValue != isFocused { needsDisplay = true } } }
    /// Spoken after the name: the following episode, or the message under the label.
    private var spokenHelp: String?
    /// What the tooltip says: the same words VoiceOver hears after the name.
    var tooltipText: String? { spokenHelp }

    private var link: CADisplayLink?

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    init(role: Role) {
        self.role = role
        super.init(frame: .zero)
        wantsLayer = true
        isHidden = true
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { link?.invalidate() }

    /// The button itself, inside the room left for the focus ring.
    var buttonRect: CGRect { bounds.insetBy(dx: FocusRingView.reach, dy: FocusRingView.reach) }

    /// Sets what the button says. The countdown starts or stops the redraw at the display's rate.
    func show(label: String, message: String? = nil, help: String? = nil, countdown: CountdownClock? = nil) {
        self.label = label
        self.message = message
        self.countdown = countdown
        spokenHelp = help ?? message
        setAccessibilityLabel(label)
        setAccessibilityHelp(spokenHelp)
        setAccessibilityValue(message)
        updateAnimation()
        needsDisplay = true
    }

    // MARK: Countdown

    private func updateAnimation() {
        let animating = countdown?.running == true && window != nil
        if animating, link == nil {
            link = displayLink(target: self, selector: #selector(frameTick(_:)))
            link?.add(to: .main, forMode: .common)
        } else if !animating, let link {
            link.invalidate()
            self.link = nil
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        updateAnimation()
    }

    @objc private func frameTick(_ link: CADisplayLink) { needsDisplay = true }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let g = NSGraphicsContext.current?.cgContext else { return }
        let r = buttonRect
        let face = isPressed ? r.insetBy(dx: 2, dy: 1) : r
        let radius = face.height / 2
        Draw.wash(g, face, radius, [Theme.cream, Theme.warm, Theme.warm, Theme.honey])
        if isHot, !isPressed { Draw.fill(face, radius, NSColor.white.withAlphaComponent(0.12)) }
        let labelFont = NSFont.systemFont(ofSize: Theme.fontBody, weight: .semibold)
        let text = r.insetBy(dx: Theme.promptPadX, dy: 0)
        if let countdown {
            let progress = min(max(countdown.progress(at: ProcessInfo.processInfo.systemUptime), 0), 1)
            let fill = CGRect(x: face.minX, y: face.minY, width: face.width * progress, height: face.height)
            if fill.width > 0 {
                g.saveGState()
                g.clip(to: fill)
                Draw.fill(face, radius, NSColor.white.withAlphaComponent(0.28))
                g.restoreGState()
            }
            Draw.rim(g, face, radius)
            PanelPaint.text(label, in: text, font: labelFont, color: Theme.ink, alignment: .center)
        } else if let message {
            Draw.rim(g, face, radius)
            PanelPaint.text(
                label, in: CGRect(x: text.minX, y: r.minY + 3, width: text.width, height: 20), font: labelFont, color: Theme.ink,
                alignment: .center)
            PanelPaint.text(
                message, in: CGRect(x: text.minX, y: r.minY + 21, width: text.width, height: 15),
                font: .systemFont(ofSize: Theme.fontSmall), color: Theme.ink, alignment: .center)
        } else {
            Draw.rim(g, face, radius)
            PanelPaint.text(label, in: r, font: labelFont, color: Theme.ink, alignment: .center)
        }
        if isFocused { PanelPaint.focus(g, r, radius: r.height / 2) }
    }

    // MARK: Pointer

    /// Only the button takes the pointer, not the room around it for the focus ring.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, let superview else { return nil }
        return buttonRect.contains(convert(point, from: superview)) ? self : nil
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        for area in trackingAreas { removeTrackingArea(area) }
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) {
        setHot(true)
        onHover?(true)
    }

    override func mouseExited(with event: NSEvent) {
        setHot(false)
        onHover?(false)
    }

    override func viewDidHide() {
        super.viewDidHide()
        onHover?(false)
    }

    func setHot(_ hot: Bool) {
        guard hot != isHot else { return }
        isHot = hot
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        isPressed = true
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        let inside = buttonRect.contains(convert(event.locationInWindow, from: nil))
        guard inside != isPressed else { return }
        isPressed = inside
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        let activate = isPressed && buttonRect.contains(convert(event.locationInWindow, from: nil))
        isPressed = false
        needsDisplay = true
        if activate { onPress?() }
    }

    /// Presses the button the way a click does (the keyboard focus, VoiceOver).
    func press() { onPress?() }

    // MARK: Accessibility

    override func accessibilityPerformPress() -> Bool {
        onPress?()
        return true
    }

    override func accessibilityFrame() -> NSRect { screenFrame(of: buttonRect) }
}
