import AppKit

/// What the window shows while no file is playing: the lantern, the name, a hint and the "Apri file"
/// button, in a 560 × 360 panel centred in the window. Same geometry and colours as
/// `windows/src/ui/empty.rs`. Only the button takes the pointer.
final class EmptyStateView: NSView {
    private let panel = LanternPanel()

    /// Called when the "Apri file" button is clicked.
    var onOpen: (() -> Void)? {
        get { panel.button.onClick }
        set { panel.button.onClick = newValue }
    }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        autoresizingMask = [.width, .height]
        addSubview(panel)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        panel.frame = CGRect(
            x: ((newSize.width - Theme.emptyW) / 2).rounded(), y: ((newSize.height - Theme.emptyH) / 2).rounded(),
            width: Theme.emptyW, height: Theme.emptyH)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self || hit === panel ? nil : hit
    }
}

/// The 560 × 360 panel: draws the lantern and holds the texts and the button.
private final class LanternPanel: NSView {
    let button = EmptyButton()
    private let name = NSTextField(labelWithString: Strings.appName)
    private let hint = NSTextField(labelWithString: Strings.emptyHint)

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.emptyW, height: Theme.emptyH))
        for (field, font) in [(name, Theme.emptyNameFont), (hint, Theme.emptyHintFont)] {
            field.font = font
            field.alignment = .center
            field.lineBreakMode = .byTruncatingTail
            addSubview(field)
        }
        name.textColor = Theme.text
        hint.textColor = Theme.textDim
        // Windows rects: name (0, 168, W, 48), hint (16, 218, W - 32, 26), text centred in each.
        name.frame = centred(CGRect(x: 0, y: 168, width: Theme.emptyW, height: 48), name)
        hint.frame = centred(CGRect(x: 16, y: 218, width: Theme.emptyW - 32, height: 26), hint)
        button.frame = CGRect(
            x: (Theme.emptyW - Theme.emptyButtonW) / 2, y: Theme.emptyH - Theme.emptyButtonH - 28,
            width: Theme.emptyButtonW, height: Theme.emptyButtonH)
        addSubview(button)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private func centred(_ rect: CGRect, _ field: NSTextField) -> CGRect {
        let h = ceil(field.intrinsicContentSize.height)
        return CGRect(x: rect.minX, y: rect.midY - h / 2, width: rect.width, height: h)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === button || hit?.superview === button ? button : nil
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let g = NSGraphicsContext.current?.cgContext else { return }
        let cx = Theme.emptyW / 2
        glow(g, cx, 112, 128, Theme.warmGlow)
        glow(g, cx, 118, 58, Theme.warm.withAlphaComponent(0.28))

        // Lantern: handle, caps, glass body and flame.
        let warm = Theme.warm
        stroke(CGRect(x: cx - 12, y: 58, width: 24, height: 26), 12, 3, warm.faded(0.9))
        fill(CGRect(x: cx - 24, y: 78, width: 48, height: 9), 3, warm)
        fill(CGRect(x: cx - 20, y: 86, width: 40, height: 56), 8, warm.withAlphaComponent(0.32))
        stroke(CGRect(x: cx - 20, y: 86, width: 40, height: 56), 8, 2, warm.faded(0.95))
        fill(CGRect(x: cx - 24, y: 141, width: 48, height: 9), 3, warm)
        fill(CGRect(x: cx - 6, y: 100, width: 12, height: 28), 6, Theme.flame)
    }

    private func fill(_ rect: CGRect, _ radius: CGFloat, _ color: NSColor) {
        color.setFill()
        NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
    }

    private func stroke(_ rect: CGRect, _ radius: CGFloat, _ width: CGFloat, _ color: NSColor) {
        let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
        path.lineWidth = width
        color.setStroke()
        path.stroke()
    }

    /// A radial glow: `inner` at the centre fading linearly to transparent at `radius`.
    private func glow(_ g: CGContext, _ x: CGFloat, _ y: CGFloat, _ radius: CGFloat, _ inner: NSColor) {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        let colors = [inner.cgColor, inner.withAlphaComponent(0).cgColor] as CFArray
        guard let gradient = CGGradient(colorsSpace: space, colors: colors, locations: [0, 1]) else { return }
        g.drawRadialGradient(
            gradient, startCenter: CGPoint(x: x, y: y), startRadius: 0, endCenter: CGPoint(x: x, y: y), endRadius: radius, options: [])
    }
}

/// The "Apri file" button: 140 × 40, radius 8, button fill (alpha ×1.8 on hover, pressed colour while
/// held) with a hairline border.
final class EmptyButton: NSView {
    var onClick: (() -> Void)?
    private let label = NSTextField(labelWithString: Strings.openFile)
    private var hovered = false
    private var pressed = false

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = Theme.buttonRadius
        label.font = .systemFont(ofSize: Theme.fontBody)
        label.textColor = Theme.text
        label.alignment = .center
        addSubview(label)
        refresh(animated: false)
        setAccessibilityRole(.button)
        setAccessibilityLabel(Strings.openFile)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        let h = ceil(label.intrinsicContentSize.height)
        label.frame = CGRect(x: 0, y: (newSize.height - h) / 2, width: newSize.width, height: h)
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        layer?.borderWidth = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { hovered = true; if !pressed { refresh(animated: true) } }
    override func mouseExited(with event: NSEvent) { hovered = false; if !pressed { refresh(animated: true) } }

    override func mouseDown(with event: NSEvent) {
        pressed = true
        refresh(animated: false)
    }

    override func mouseDragged(with event: NSEvent) {
        guard pressed else { return }
        hovered = bounds.contains(convert(event.locationInWindow, from: nil))
        refresh(animated: false)
    }

    override func mouseUp(with event: NSEvent) {
        guard pressed else { return }
        pressed = false
        hovered = bounds.contains(convert(event.locationInWindow, from: nil))
        refresh(animated: true)
        if hovered { onClick?() }
    }

    override func accessibilityPerformPress() -> Bool {
        onClick?()
        return true
    }

    private func refresh(animated: Bool) {
        let color = pressed && hovered ? Theme.pressedBg : Theme.buttonBg.faded(hovered ? 1.8 : 1)
        CATransaction.begin()
        CATransaction.setDisableActions(!animated)
        if animated {
            CATransaction.setAnimationDuration(Theme.hoverAnim)
            CATransaction.setAnimationTimingFunction(Theme.easeOut)
        }
        layer?.backgroundColor = color.cgColor
        layer?.borderColor = Theme.buttonBorder.cgColor
        CATransaction.commit()
    }
}
