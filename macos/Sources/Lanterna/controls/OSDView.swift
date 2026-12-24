import AppKit

/// The capsule that briefly names what just changed ("Volume 80 %", "+5 s", "Impossibile aprire il file").
/// Fades in while sliding down 5 pt, holds, fades out sliding back; one one-shot timer, nothing runs
/// while it is hidden.
final class OSDView: NSView {
    // The corner radius stays that of the one-line capsule when a long notice makes it taller.
    private let glass = GlassLayer(tint: Theme.floatingGlass, radius: Theme.osdPillH / 2)
    /// The text label of the pill (internal so a test can compare the room it needs with the room it has).
    let field = NSTextField(labelWithString: "")
    private let icon = NoticeIconView()
    private var hideWork: DispatchWorkItem?
    /// Width of the capsule for the current text.
    private(set) var pillWidth: CGFloat = 0
    /// Lines the current text takes, and how much taller than the one-line pill the capsule is: the line below it
    /// (the cast status) stays under it until it has faded out.
    private(set) var lines = 1
    var extraHeight: CGFloat { NoticeLayout.extraHeight(lines: lines) }
    /// Called when `extraHeight` changes, so that what sits below the capsule moves.
    var onExtraHeightChange: (() -> Void)?

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.osdW, height: Theme.osdH))
        wantsLayer = true
        alphaValue = 0
        layer?.addSublayer(glass)
        field.font = Theme.osdFont
        field.textColor = Theme.text
        field.alignment = .center
        // A text wider than its room wraps onto up to `NoticeLayout.maxLines` lines and ends in an ellipsis.
        field.lineBreakMode = .byTruncatingTail
        field.usesSingleLineMode = false
        field.cell?.wraps = true
        field.cell?.truncatesLastVisibleLine = true
        field.maximumNumberOfLines = 1
        addSubview(field)
        icon.isHidden = true
        addSubview(icon)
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
    func show(_ text: String, severity: NoticeSeverity = .info, hold: TimeInterval? = nil, maxWidth: CGFloat = Theme.osdW) {
        let hold = hold ?? severity.hold
        let font = Theme.osdFont
        // The label's cell needs more than the bare text (its own insets): measure with a cell, so the pill is wide
        // enough for the text to be drawn whole in every language.
        let measured = NSAttributedString(string: text, attributes: [.font: font])
        field.attributedStringValue = measured
        field.lineBreakMode = .byTruncatingTail
        let cellWidth = ceil(field.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: 100_000, height: 100)).width ?? 0)
        let textWidth = max(ceil(measured.size().width), cellWidth - NoticeLayout.cellInset)
        let width = severity.pillWidth(text: textWidth, maxWidth: maxWidth)
        pillWidth = width
        icon.severity = severity
        let room = severity.textWidth(pill: width)
        // The text cell keeps a little room on each side: the text is wrapped at what is left.
        let lines = NoticeLayout.lineCount(text, font: font, width: room - NoticeLayout.cellInset)
        let heightChanged = lines != self.lines
        self.lines = lines
        let pillH = NoticeLayout.pillHeight(lines: lines)
        frame.size.height = max(Theme.osdH, pillH)
        if lines > 1 {
            // Every line has the same height, so that a script with tall glyphs does not change the spacing.
            let style = NSMutableParagraphStyle()
            style.alignment = .center
            // Words wrap; the last line allowed ends in an ellipsis (`truncatesLastVisibleLine`).
            style.lineBreakMode = .byWordWrapping
            style.minimumLineHeight = NoticeLayout.lineHeight
            style.maximumLineHeight = NoticeLayout.lineHeight
            let lift = (NoticeLayout.lineHeight - ceil(font.ascender - font.descender + font.leading)) / 2
            field.attributedStringValue = NSAttributedString(
                string: text,
                attributes: [.font: font, .foregroundColor: Theme.text, .paragraphStyle: style, .baselineOffset: lift])
            field.lineBreakMode = .byWordWrapping
        } else {
            field.attributedStringValue = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: Theme.text])
            field.alignment = .center
            field.lineBreakMode = .byTruncatingTail
        }
        field.maximumNumberOfLines = lines
        let h = lines > 1 ? NoticeLayout.lineHeight * CGFloat(lines) : ceil(field.intrinsicContentSize.height)
        withoutActions {
            glass.frame = CGRect(x: (Theme.osdW - width) / 2, y: 0, width: width, height: pillH)
            let top = lines > 1 ? NoticeLayout.textTop(lines: lines) : (Theme.osdPillH - h) / 2
            field.frame = CGRect(
                x: glass.frame.minX + Theme.osdPadX + severity.iconExtent, y: glass.frame.minY + top, width: room, height: h)
            icon.frame = CGRect(
                x: glass.frame.minX + Theme.osdPadX, y: glass.frame.minY + (pillH - Theme.osdIcon) / 2,
                width: Theme.osdIcon, height: Theme.osdIcon)
        }
        if heightChanged { onExtraHeightChange?() }
        if !isActive || alphaValue < 1 { fade(to: 1, duration: Theme.osdFadeIn) }
        isActive = true
        hideWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.isActive = false
            self?.fade(to: 0, duration: Theme.osdFadeOut) { [weak self] in
                guard let self, !isActive, self.lines != 1 else { return }
                self.lines = 1
                onExtraHeightChange?()
            }
        }
        hideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Theme.osdFadeIn + hold, execute: work)
    }

    /// Takes the message away now, as if its hold had ended (what it waited for is over).
    func dismiss() {
        hideWork?.cancel()
        guard isActive else { return }
        isActive = false
        fade(to: 0, duration: Theme.osdFadeOut) { [weak self] in
            guard let self, !isActive, self.lines != 1 else { return }
            self.lines = 1
            onExtraHeightChange?()
        }
    }

    /// Fades the message and slides it by `Theme.osdSlide` on the settling curve (the opacity alone is
    /// plain ease-out).
    private func fade(to alpha: CGFloat, duration: TimeInterval, completion: (() -> Void)? = nil) {
        let from = Double(layer?.presentation()?.opacity ?? Float(alphaValue))
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = Theme.easeOut
            animator().alphaValue = alpha
        } completionHandler: {
            completion?()
        }
        let to = Double(alpha)
        let slide = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let a = from + (to - from) * Motion.easeOutCubic(u)
            return -Double(Theme.osdSlide) * (1 - Motion.settle(a))
        }
        layer?.add(slide, forKey: "slide")
    }
}

/// The severity icon of a notice: an amber triangle for a warning, a red disc for an error. The shapes differ
/// so that the severity does not depend on colour alone (`Canvas::notice_icon` in `windows/kit/src/draw/gfx.rs`).
private final class NoticeIconView: NSView {
    var severity = NoticeSeverity.info {
        didSet { if oldValue != severity { needsDisplay = true; isHidden = !severity.hasIcon } }
    }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func draw(_ dirtyRect: NSRect) {
        guard severity.hasIcon, let context = NSGraphicsContext.current?.cgContext else { return }
        let r = bounds, d = min(r.width, r.height)
        let cx = r.midX, cy = r.midY
        let mark = severity == .error ? Theme.noticeErrorMark : Theme.ink
        // The mark: a stem from `y0` and a dot below it, together `span` tall.
        func exclaim(_ y0: CGFloat, _ span: CGFloat, _ stem: CGFloat) {
            let w = max(d * 0.15, 1.4)
            context.setStrokeColor(mark.cgColor)
            context.setLineWidth(w)
            context.move(to: CGPoint(x: cx, y: y0))
            context.addLine(to: CGPoint(x: cx, y: y0 + span * stem))
            context.strokePath()
            let dot = w * 0.62
            context.setFillColor(mark.cgColor)
            context.fillEllipse(in: CGRect(x: cx - dot, y: y0 + span * 0.88 - dot, width: 2 * dot, height: 2 * dot))
        }
        if severity == .error {
            context.setFillColor(Theme.noticeError.cgColor)
            context.fillEllipse(in: CGRect(x: cx - d / 2, y: cy - d / 2, width: d, height: d))
            exclaim(cy - d * 0.27, d * 0.54, 0.60)
        } else {
            let h = d * 0.92, half = d / 2
            let top = cy - h / 2
            context.setFillColor(Theme.noticeWarning.cgColor)
            context.addLines(between: [CGPoint(x: cx, y: top), CGPoint(x: cx + half, y: top + h), CGPoint(x: cx - half, y: top + h)])
            context.closePath()
            context.fillPath()
            exclaim(top + h * 0.34, h * 0.52, 0.60)
        }
    }
}
