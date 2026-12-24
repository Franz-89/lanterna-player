import AppKit

/// A control with a capsule fill that fades in on hover (with a thin light border) and turns brighter while
/// pressed (Windows `draw_hover` and `draw_widget`).
/// Subclasses add the content on top: an icon or a text.
class HoverControl: NSView {
    var onClick: (() -> Void)?
    /// The pointer entered or left, whether or not the control is enabled (a disabled one still has a tooltip).
    var onHoverChanged: ((Bool) -> Void)?
    /// A disabled control ignores the pointer and shows no fill.
    var isEnabled = true {
        didSet {
            guard oldValue != isEnabled else { return }
            if !isEnabled { hovered = false; pressed = false }
            updateFill(animated: true)
            needsContentUpdate()
        }
    }
    /// Whether the control reacts at all (a plain label does not).
    var isClickable = true
    /// Called when assistive technology puts its focus on this control, so the owner can show the controls.
    var onAccessibilityFocus: (() -> Void)?
    private(set) var hovered = false
    private(set) var pressed = false
    private let fill = CALayer()

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        fill.borderColor = Theme.buttonBorder.cgColor
        fill.backgroundColor = Theme.hoverBg.cgColor
        fill.opacity = 0
        layer?.addSublayer(fill)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Called when `isEnabled` changes so the content can be redrawn in the right colour.
    func needsContentUpdate() {}

    // MARK: Accessibility

    override func isAccessibilityElement() -> Bool { true }
    /// One element per control: the symbol or the text drawn inside it is not a separate thing to read.
    override func accessibilityChildren() -> [Any]? { [] }
    /// The control works for the pointer but not for a screen reader (the volume while a receiver has it).
    var accessibilityUnavailable = false
    override func isAccessibilityEnabled() -> Bool { isEnabled && !accessibilityUnavailable }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled, !accessibilityUnavailable, isClickable else { return false }
        onClick?()
        return true
    }

    override func setAccessibilityFocused(_ focused: Bool) {
        super.setAccessibilityFocused(focused)
        if focused { onAccessibilityFocus?() }
    }

    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// Places the content; called whenever the size changes.
    func layoutContent() {}

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions {
            fill.frame = bounds
            fill.cornerRadius = bounds.height / 2
        }
        layoutContent()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        fill.contentsScale = scale
        fill.borderWidth = Theme.hairline(scale: scale)
    }

    // MARK: Pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) {
        setHovered(true)
        onHoverChanged?(true)
    }

    override func mouseExited(with event: NSEvent) {
        setHovered(false)
        onHoverChanged?(false)
    }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled, isClickable else { return }
        pressed = true
        updateFill(animated: false)
    }

    override func mouseDragged(with event: NSEvent) {
        guard pressed else { return }
        let inside = bounds.contains(convert(event.locationInWindow, from: nil))
        if inside != hovered { hovered = inside }
        updateFill(animated: false)
    }

    override func mouseUp(with event: NSEvent) {
        guard pressed else { return }
        pressed = false
        let inside = bounds.contains(convert(event.locationInWindow, from: nil))
        hovered = inside
        updateFill(animated: true)
        if inside { onClick?() }
    }

    private func setHovered(_ value: Bool) {
        guard isEnabled, isClickable, value != hovered else { return }
        hovered = value
        if !pressed { updateFill(animated: true) }
    }

    /// Hover fades in and out over `Theme.hoverAnim`; pressed switches at once.
    private func updateFill(animated: Bool) {
        let color = (pressed && hovered ? Theme.pressedBg : Theme.hoverBg).cgColor
        let opacity: Float = isEnabled && (hovered || pressed) ? 1 : 0
        if animated {
            CATransaction.begin()
            CATransaction.setAnimationDuration(Theme.hoverAnim)
            CATransaction.setAnimationTimingFunction(Theme.easeOut)
            fill.backgroundColor = color
            fill.opacity = opacity
            CATransaction.commit()
        } else {
            withoutActions {
                fill.backgroundColor = color
                fill.opacity = opacity
            }
        }
    }
}

/// Runs `body` without Core Animation's implicit animations.
func withoutActions(_ body: () -> Void) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    body()
    CATransaction.commit()
}
