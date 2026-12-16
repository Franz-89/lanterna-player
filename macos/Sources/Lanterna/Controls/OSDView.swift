import AppKit

/// The capsule that briefly names what just changed ("Volume 80 %", "+5 s", "Impossibile aprire il file").
/// Fades in while sliding down 5 pt, holds, fades out sliding back; one one-shot timer, nothing runs
/// while it is hidden.
final class OSDView: NSView {
    private let glass = GlassLayer(tint: Theme.floatingGlass)
    private let field = NSTextField(labelWithString: "")
    private var hideWork: DispatchWorkItem?
    /// Width of the capsule for the current text.
    private(set) var pillWidth: CGFloat = 0

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.osdW, height: Theme.osdH))
        wantsLayer = true
        alphaValue = 0
        layer?.addSublayer(glass)
        field.font = Theme.osdFont
        field.textColor = Theme.text
        field.alignment = .center
        field.lineBreakMode = .byTruncatingTail
        addSubview(field)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Messages are announced (`Announcer`), not read from the pill.
    override func accessibilityChildren() -> [Any]? { [] }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    /// Whether the message is on screen or on its way there.
    private(set) var isActive = false

    /// Shows `text`, holds it for `hold` seconds after the fade-in, then fades out. A new message
    /// replaces the current one and restarts the hold. The capsule is at most `maxWidth` wide.
    func show(_ text: String, hold: TimeInterval = Theme.osdHold, maxWidth: CGFloat = Theme.osdW) {
        field.stringValue = text
        let textWidth = ceil(field.attributedStringValue.size().width)
        let width = max(min(textWidth + 2 * Theme.osdPadX + 12, Theme.osdW, maxWidth), 1)
        pillWidth = width
        let h = ceil(field.intrinsicContentSize.height)
        withoutActions {
            glass.frame = CGRect(x: (Theme.osdW - width) / 2, y: (Theme.osdH - Theme.osdPillH) / 2, width: width, height: Theme.osdPillH)
            field.frame = CGRect(
                x: glass.frame.minX + Theme.osdPadX, y: glass.frame.minY + (Theme.osdPillH - h) / 2,
                width: max(width - 2 * Theme.osdPadX, 0), height: h)
        }
        if !isActive || alphaValue < 1 { fade(to: 1, duration: Theme.osdFadeIn) }
        isActive = true
        hideWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.isActive = false
            self?.fade(to: 0, duration: Theme.osdFadeOut)
        }
        hideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Theme.osdFadeIn + hold, execute: work)
    }

    /// Fades the message and slides it by `Theme.osdSlide` on the settling curve (the opacity alone is
    /// plain ease-out).
    private func fade(to alpha: CGFloat, duration: TimeInterval) {
        let from = Double(layer?.presentation()?.opacity ?? Float(alphaValue))
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = Theme.easeOut
            animator().alphaValue = alpha
        }
        let to = Double(alpha)
        let slide = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let a = from + (to - from) * Motion.easeOutCubic(u)
            return -Double(Theme.osdSlide) * (1 - Motion.settle(a))
        }
        layer?.add(slide, forKey: "slide")
    }
}
