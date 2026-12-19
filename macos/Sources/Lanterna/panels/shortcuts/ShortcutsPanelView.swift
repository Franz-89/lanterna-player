import AppKit

/// An accessibility stand-in for a part of the panel, which is drawn rather than made of views.
private final class ShortcutsElement: NSAccessibilityElement {
    var press: (() -> Void)?
    override func accessibilityPerformPress() -> Bool {
        press?()
        return press != nil
    }
}

/// The keyboard shortcuts panel: the same glass layer as the settings, wider, with the topics of
/// `KeyBindings` listed in columns and the keys drawn as small key caps. Paints `ShortcutsPanelModel`; the
/// model decides everything else. Port of `ShortcutsPanel::draw` in `windows/src/panels/shortcuts/shortcuts_panel.rs`.
/// Built on first open, never at launch.
final class ShortcutsPanelView: NSView {
    private let glass = GlassLayer(tint: Theme.settingsBg, radius: Theme.settingsRadius)
    let content: ShortcutsContentView

    var onOutcome: ((ShortcutsOutcome) -> Void)? {
        get { content.onOutcome }
        set { content.onOutcome = newValue }
    }

    var model: ShortcutsPanelModel {
        get { content.model }
        set { content.model = newValue }
    }

    override var isFlipped: Bool { true }

    init(model: ShortcutsPanelModel) {
        content = ShortcutsContentView(model: model)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        addSubview(content)
        content.autoresizingMask = [.width, .height]
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(Strings.text(.shortcutsTitle))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    override func layout() {
        super.layout()
        withoutActions { glass.frame = bounds }
        content.frame = bounds
    }

    /// Takes a new size (the window was resized).
    func setSize(width: CGFloat, height: CGFloat) {
        content.model.setSize(width: width, height: height)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    func handle(key: SettingsKey) {
        content.apply(content.model.key(key))
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    func handle(scroll: AboutScroll) {
        content.model.scrollKey(scroll)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// Replaces the content (the panel opens again) and starts at the top.
    func reset(model: ShortcutsPanelModel) {
        content.model = model
        refreshLanguage()
    }

    /// The interface language changed while the panel is open: the owner builds the model again.
    func refreshLanguage() {
        setAccessibilityLabel(Strings.text(.shortcutsTitle))
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// How wide a text is in a face: the same fonts the panel is drawn with.
    static func measure(_ text: String, _ face: ShortcutFace) -> CGFloat {
        let font = face == .cap ? ShortcutsContentView.capFont : ShortcutsContentView.descFont
        return ceil(NSAttributedString(string: text, attributes: [.font: font]).size().width)
    }
}

/// The painted part of the panel and its pointer events.
final class ShortcutsContentView: NSView {
    var model: ShortcutsPanelModel
    var onOutcome: ((ShortcutsOutcome) -> Void)?
    private var elements: [ShortcutsElement] = []

    static var capFont: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .semibold) }
    static var descFont: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    private var bodyFont: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }

    override var isFlipped: Bool { true }

    init(model: ShortcutsPanelModel) {
        self.model = model
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func apply(_ outcome: ShortcutsOutcome) {
        if outcome != .none { onOutcome?(outcome) }
    }

    // MARK: Pointer

    private func hit(_ event: NSEvent) -> ShortcutsPart? {
        let p = convert(event.locationInWindow, from: nil)
        return model.hit(p.x, p.y)
    }

    override func mouseMoved(with event: NSEvent) {
        let part = hit(event)
        guard part != model.hot, model.pressed == nil else { return }
        model.hot = part
        needsDisplay = true
    }

    override func mouseExited(with event: NSEvent) {
        guard model.hot != nil else { return }
        model.hot = nil
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        model.pressed = hit(event)
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        // The pressed part stays pressed; releasing away from it does nothing.
        let part = hit(event)
        let hot = part == model.pressed ? part : nil
        if hot != model.hot {
            model.hot = hot
            needsDisplay = true
        }
    }

    override func mouseUp(with event: NSEvent) {
        guard let pressed = model.pressed else { return }
        model.pressed = nil
        let over = hit(event) == pressed
        model.hot = hit(event)
        if over { apply(model.click(pressed)) }
        needsDisplay = true
    }

    override func scrollWheel(with event: NSEvent) {
        guard model.maxScroll > 0 else { return }
        let delta = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 12
        model.scrollBy(-delta)
        model.hot = hit(event)
        needsDisplay = true
        refreshAccessibility()
    }

    // MARK: Accessibility

    func refreshAccessibility() {
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    override func accessibilityChildren() -> [Any]? {
        var out: [ShortcutsElement] = []
        out.append(element(role: .button, label: Strings.text(.shortcutsClose), rect: model.closeRect, closes: true))
        for item in model.items {
            out.append(element(role: .staticText, label: item.name, rect: item.rect, closes: false))
        }
        elements = out
        return out
    }

    private func element(role: NSAccessibility.Role, label: String, rect: CGRect, closes: Bool) -> ShortcutsElement {
        let element = ShortcutsElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityFrame(screenFrame(of: rect))
        element.setAccessibilityRole(role)
        element.setAccessibilityLabel(label)
        element.setAccessibilityEnabled(true)
        if closes {
            element.press = { [weak self] in
                guard let self else { return }
                self.apply(self.model.click(.close))
            }
        }
        return element
    }

    /// A rectangle of this (flipped) view in screen coordinates.
    func screenFrame(of rect: CGRect) -> CGRect {
        let inWindow = convert(rect, to: nil)
        return window?.convertToScreen(inWindow) ?? inWindow
    }

    // MARK: Drawing

    private func highlight(_ part: ShortcutsPart) -> NSColor? {
        if model.pressed == part { return Theme.pressedBg }
        if model.hot == part { return Theme.hoverBg }
        return nil
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        let w = model.width, x = Theme.settingsPad, head = Theme.settingsHeaderH
        // The panel is wide, so far more of the picture lies behind it than behind the settings: a second
        // coat of the same tint keeps the text legible over bright video.
        PanelPaint.fill(ctx, CGRect(x: 0, y: 0, width: w, height: model.height), radius: Theme.settingsRadius, Theme.settingsBg.withAlphaComponent(0.6))
        PanelPaint.text(
            Strings.text(.shortcutsTitle), in: CGRect(x: x, y: 18, width: w - 2 * x - 44, height: 36), font: Theme.titleFont,
            color: Theme.text, alignment: .left)
        let close = model.closeRect
        PanelPaint.fill(ctx, close, radius: close.height / 2, highlight(.close) ?? Theme.buttonBg)
        PanelPaint.stroke(ctx, close, radius: close.height / 2, width: hairline, Theme.buttonBorder)
        PanelPaint.symbol(Theme.symbolClose, in: close)
        if model.focusVisible { PanelPaint.focus(ctx, close, radius: close.height / 2) }
        PanelPaint.fill(ctx, CGRect(x: x, y: head - 10, width: model.innerW, height: hairline), radius: 0, Theme.buttonBorder)

        let viewport = model.viewportHeight
        ctx.saveGState()
        ctx.clip(to: CGRect(x: 0, y: head, width: w, height: viewport))
        drawContent(ctx, hairline: hairline)
        ctx.restoreGState()

        // Scroll cues: a fade where more content waits, and a thin bar.
        guard model.maxScroll > 0 else { return }
        let band: CGFloat = 6
        for i in 0..<5 {
            let a = 0.8 - 0.16 * CGFloat(i)
            let k = CGFloat(i) * band
            let tint = Theme.settingsBg.withAlphaComponent(a * 0.8)
            if model.scroll < model.maxScroll - 1 {
                PanelPaint.fill(ctx, CGRect(x: 0, y: head + viewport - k - band, width: w, height: band), radius: 0, tint)
            }
            if model.scroll > 1 {
                PanelPaint.fill(ctx, CGRect(x: 0, y: head + k, width: w, height: band), radius: 0, tint)
            }
        }
        let h = viewport * viewport / (viewport + model.maxScroll)
        let y = head + (viewport - h) * model.scroll / model.maxScroll
        PanelPaint.fill(ctx, CGRect(x: w - 9, y: y, width: 3, height: h), radius: 1.5, Theme.sliderBuffered)
    }

    private func drawContent(_ ctx: CGContext, hairline: CGFloat) {
        for p in model.placed {
            let r = p.rect.offsetBy(dx: 0, dy: -model.scroll)
            guard model.isVisible(r) else { continue }
            if let e = p.entry, let parts = p.parts {
                drawEntry(ctx, r, model.groups[p.group].entries[e], parts, hairline: hairline)
            } else {
                PanelPaint.text(
                    model.groups[p.group].title, in: CGRect(x: r.minX, y: r.minY, width: r.width, height: r.height - 4), font: bodyFont,
                    color: Theme.warm, alignment: .left)
                PanelPaint.fill(ctx, CGRect(x: r.minX, y: r.maxY - hairline - 2, width: r.width, height: hairline), radius: 0, Theme.buttonBorder)
            }
        }
    }

    private func drawEntry(_ ctx: CGContext, _ r: CGRect, _ e: ShortcutEntry, _ parts: ShortcutsPanelModel.EntryLayout, hairline: CGFloat) {
        func at(_ p: CGRect) -> CGRect { CGRect(x: r.minX + p.minX, y: r.minY + p.minY, width: p.width, height: p.height) }
        for (cap, rect) in parts.chips {
            let k = at(rect)
            PanelPaint.fill(ctx, k, radius: 6, NSColor.white.withAlphaComponent(0.12))
            PanelPaint.stroke(ctx, k, radius: 6, width: hairline, Theme.buttonBorder)
            PanelPaint.fill(ctx, CGRect(x: k.minX + 4, y: k.maxY - 3, width: k.width - 8, height: 1.5), radius: 0.75, NSColor.black.withAlphaComponent(0.3))
            PanelPaint.text(cap, in: CGRect(x: k.minX, y: k.minY - 1, width: k.width, height: k.height), font: Self.capFont, color: Theme.text, alignment: .center)
        }
        for slash in parts.slashes {
            let s = at(slash)
            PanelPaint.text("/", in: CGRect(x: s.minX + 4, y: s.minY, width: s.width - 4, height: s.height), font: Self.descFont, color: Theme.textDim, alignment: .left)
        }
        PanelPaint.text(e.description, in: at(parts.desc), font: Self.descFont, color: Theme.text, alignment: .left)
    }
}
