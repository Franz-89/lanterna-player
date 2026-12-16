import AppKit

/// The pill that briefly names what just changed ("Volume 80 %", "+5 s", "Impossibile aprire il file").
/// Fades in, holds, fades out; one one-shot timer, nothing runs while it is hidden.
final class OSDView: NSView {
    private let pill = NSView()
    private let field = NSTextField(labelWithString: "")
    private var hideWork: DispatchWorkItem?

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.osdW, height: Theme.osdH))
        wantsLayer = true
        alphaValue = 0
        pill.wantsLayer = true
        pill.layer?.backgroundColor = Theme.osdBg.cgColor
        pill.layer?.cornerRadius = Theme.osdPillH / 2
        pill.layer?.borderColor = Theme.barBorder.cgColor
        field.font = Theme.osdFont
        field.textColor = Theme.text
        field.alignment = .center
        field.lineBreakMode = .byTruncatingTail
        pill.addSubview(field)
        addSubview(pill)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        pill.layer?.borderWidth = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
    }

    /// Shows `text`, holds it for `hold` seconds after the fade-in, then fades out. A new message
    /// replaces the current one and restarts the hold.
    func show(_ text: String, hold: TimeInterval = Theme.osdHold) {
        field.stringValue = text
        let textWidth = ceil(field.attributedStringValue.size().width)
        let width = min(textWidth + 2 * Theme.osdPadX + 12, Theme.osdW)
        pill.frame = CGRect(x: (Theme.osdW - width) / 2, y: (Theme.osdH - Theme.osdPillH) / 2, width: width, height: Theme.osdPillH)
        let h = ceil(field.intrinsicContentSize.height)
        field.frame = CGRect(x: Theme.osdPadX, y: (Theme.osdPillH - h) / 2, width: width - 2 * Theme.osdPadX, height: h)
        fade(to: 1, duration: Theme.osdFadeIn)
        hideWork?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.fade(to: 0, duration: Theme.osdFadeOut) }
        hideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Theme.osdFadeIn + hold, execute: work)
    }

    private func fade(to alpha: CGFloat, duration: TimeInterval) {
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = Theme.easeOut
            animator().alphaValue = alpha
        }
    }
}
