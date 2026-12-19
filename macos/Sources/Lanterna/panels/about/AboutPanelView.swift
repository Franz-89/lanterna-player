import AppKit

/// An accessibility stand-in for a part of the panel, which is drawn rather than made of views.
private final class AboutElement: NSAccessibilityElement {
    var press: (() -> Void)?
    override func accessibilityPerformPress() -> Bool {
        press?()
        return press != nil
    }
}

/// The About panel: the same glass layer as the settings, with the lantern, the version, two buttons and the
/// list of bundled libraries drawn on top. Paints `AboutPanelModel`; the model decides everything else. Port of
/// `AboutPanel::draw` in `windows/src/panels/about/about_panel.rs`. Built on first open, never at launch.
final class AboutPanelView: NSView {
    private let glass = GlassLayer(tint: Theme.settingsBg, radius: Theme.settingsRadius)
    let content: AboutContentView

    /// What the user asked for: a close, or one of the two folders.
    var onOutcome: ((AboutOutcome) -> Void)? {
        get { content.onOutcome }
        set { content.onOutcome = newValue }
    }

    var model: AboutPanelModel {
        get { content.model }
        set { content.model = newValue }
    }

    override var isFlipped: Bool { true }

    init(model: AboutPanelModel) {
        content = AboutContentView(model: model)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        addSubview(content)
        content.autoresizingMask = [.width, .height]
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(Strings.about)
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

    /// Takes a new height (the window was resized).
    func setHeight(_ height: CGFloat) {
        content.model.setHeight(height)
        content.needsDisplay = true
    }

    /// Gives the keyboard to the panel: it reacts to keys through these methods, not as a responder.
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
    func reset(model: AboutPanelModel) {
        content.model = model
        setAccessibilityLabel(Strings.about)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// The interface language changed while the panel is open: the texts are painted again in the new language.
    func refreshLanguage() {
        setAccessibilityLabel(Strings.about)
        content.needsDisplay = true
        content.refreshAccessibility()
    }
}

/// The painted part of the panel and its pointer events.
final class AboutContentView: NSView {
    var model: AboutPanelModel
    var onOutcome: ((AboutOutcome) -> Void)?
    private var elements: [AboutElement] = []

    override var isFlipped: Bool { true }

    init(model: AboutPanelModel) {
        self.model = model
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func apply(_ outcome: AboutOutcome) {
        if outcome != .none { onOutcome?(outcome) }
    }

    // MARK: Pointer

    private func hit(_ event: NSEvent) -> AboutPart? {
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
        refreshAccessibility()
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
        var out: [AboutElement] = []
        out.append(element(role: .button, label: Strings.aboutClose, value: nil, rect: AboutPanelModel.closeRect, part: .close))
        out.append(element(role: .staticText, label: Strings.aboutVersionLabel(model.version), value: nil, rect: model.versionRect, part: nil))
        for (part, label) in [(AboutPart.licences, Strings.aboutOpenLicences), (.notices, Strings.aboutOpenNotices)] {
            if let rect = model.rect(of: part) { out.append(element(role: .button, label: label, value: nil, rect: rect, part: part)) }
        }
        for (i, text) in model.itemTexts.enumerated() {
            out.append(element(role: .staticText, label: text, value: nil, rect: model.itemRect(i), part: nil))
        }
        elements = out
        return out
    }

    private func element(role: NSAccessibility.Role, label: String, value: Any?, rect: CGRect, part: AboutPart?) -> AboutElement {
        let element = AboutElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityFrame(screenFrame(of: rect))
        element.setAccessibilityRole(role)
        element.setAccessibilityLabel(label)
        element.setAccessibilityValue(value)
        element.setAccessibilityEnabled(true)
        if let part {
            element.press = { [weak self] in
                guard let self else { return }
                self.apply(self.model.click(part))
                self.needsDisplay = true
            }
        }
        return element
    }

    /// A rectangle of this (flipped) view in screen coordinates (see `SettingsContentView.screenFrame`).
    func screenFrame(of rect: CGRect) -> CGRect {
        let inWindow = convert(rect, to: nil)
        return window?.convertToScreen(inWindow) ?? inWindow
    }

    // MARK: Drawing

    private var body: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    private var small: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    private var button: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    private func highlight(_ part: AboutPart) -> NSColor? {
        if model.pressed == part { return Theme.pressedBg }
        if model.hot == part { return Theme.hoverBg }
        return nil
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        let w = Theme.settingsW, x = Theme.settingsPad, head = Theme.settingsHeaderH

        PanelPaint.text(
            Strings.about, in: CGRect(x: x, y: 18, width: w - 2 * x - 44, height: 36), font: Theme.titleFont, color: Theme.text, alignment: .left)
        let close = AboutPanelModel.closeRect
        PanelPaint.fill(ctx, close, radius: close.height / 2, highlight(.close) ?? Theme.buttonBg)
        PanelPaint.stroke(ctx, close, radius: close.height / 2, width: hairline, Theme.buttonBorder)
        PanelPaint.symbol(Theme.symbolClose, in: close)
        if model.focusVisible && model.focus == .close { PanelPaint.focus(ctx, close, radius: close.height / 2) }
        PanelPaint.fill(ctx, CGRect(x: x, y: head - 10, width: AboutPanelModel.innerW, height: hairline), radius: 0, Theme.buttonBorder)

        // Everything below the header scrolls under it.
        ctx.saveGState()
        ctx.clip(to: CGRect(x: 0, y: head, width: w, height: model.viewportHeight))
        drawContent(ctx, hairline: hairline)
        ctx.restoreGState()
        if model.maxScroll > 0 {
            let viewport = model.viewportHeight
            let h = viewport * viewport / (viewport + model.maxScroll)
            let y = head + (viewport - h) * model.scroll / model.maxScroll
            PanelPaint.fill(ctx, CGRect(x: w - 9, y: y, width: 3, height: h), radius: 1.5, Theme.sliderBuffered)
        }
    }

    private func drawContent(_ ctx: CGContext, hairline: CGFloat) {
        let x = Theme.settingsPad, iw = AboutPanelModel.innerW, sy = model.scroll
        let l = model.layout

        // The lantern of the empty state, scaled down, centred on the panel.
        let k = AboutPanelModel.lanternK
        ctx.saveGState()
        ctx.translateBy(x: Theme.settingsW / 2 - Theme.lanternSize / 2 * k, y: 84 - sy - Theme.lanternTop * k)
        ctx.scaleBy(x: k, y: k)
        LanternArt.draw(ctx)
        ctx.restoreGState()

        PanelPaint.text(Strings.appName, in: CGRect(x: x, y: 140 - sy, width: iw, height: 44), font: Theme.emptyNameFont, color: Theme.text, alignment: .center)
        PanelPaint.text(
            Strings.aboutVersionLabel(model.version), in: model.versionRect, font: Theme.emptyHintFont, color: Theme.textDim, alignment: .center)
        PanelPaint.text(Strings.aboutTagline, in: CGRect(x: x, y: 212 - sy, width: iw, height: 24), font: Theme.emptyHintFont, color: Theme.text, alignment: .center)

        let radius = Theme.controlRadius
        for (part, label) in [(AboutPart.licences, Strings.aboutOpenLicences), (.notices, Strings.aboutOpenNotices)] {
            guard let r = model.rect(of: part) else { continue }
            PanelPaint.fill(ctx, r, radius: radius, highlight(part) ?? Theme.buttonBg)
            PanelPaint.stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
            PanelPaint.stroke(ctx, r.insetBy(dx: 1, dy: 1), radius: radius - 1, width: 1, NSColor.black.withAlphaComponent(0.15))
            PanelPaint.text(label, in: r, font: button, color: Theme.text, alignment: .center)
            if model.focusVisible && model.focus == part { PanelPaint.focus(ctx, r, radius: radius) }
        }

        PanelPaint.fill(ctx, CGRect(x: x, y: l.separatorY - sy, width: iw, height: hairline), radius: 0, Theme.buttonBorder)
        PanelPaint.text(Strings.aboutComponents, in: CGRect(x: x, y: l.headingY - sy, width: iw, height: 22), font: body, color: Theme.text, alignment: .left)

        if model.content.components.isEmpty {
            PanelPaint.text(Strings.aboutNoLicences, in: model.itemRect(0), font: small, color: Theme.textDim, alignment: .left)
            return
        }
        for (i, component) in model.content.components.enumerated() {
            let r = model.itemRect(i)
            guard model.isVisible(r) else { continue }
            PanelPaint.text(component.name, in: CGRect(x: r.minX, y: r.minY + 3, width: r.width, height: 20), font: body, color: Theme.text, alignment: .left)
            PanelPaint.text(component.detail, in: CGRect(x: r.minX, y: r.minY + 22, width: r.width, height: 18), font: small, color: Theme.textDim, alignment: .left)
        }
    }
}
