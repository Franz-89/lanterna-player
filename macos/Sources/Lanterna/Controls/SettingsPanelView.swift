import AppKit

/// The settings panel: a glass layer (shared recipe, painted once per size) with the title, the rows and the
/// controls drawn on top. Paints `SettingsPanelModel`; the model decides everything else. Port of
/// `SettingsPanel::draw` in `windows/src/ui/settings_panel.rs`. Built on first open, never at launch.
final class SettingsPanelView: NSView {
    private let glass = GlassLayer(tint: Theme.settingsBg, radius: Theme.settingsRadius)
    let content: SettingsContentView

    /// What the user did: a changed value or a request to close.
    var onOutcome: ((SettingsOutcome) -> Void)? {
        get { content.onOutcome }
        set { content.onOutcome = newValue }
    }

    var model: SettingsPanelModel {
        get { content.model }
        set { content.model = newValue }
    }

    override var isFlipped: Bool { true }

    init(model: SettingsPanelModel) {
        content = SettingsContentView(model: model)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        addSubview(content)
        content.autoresizingMask = [.width, .height]
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(Strings.settingsTitle)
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

    /// Gives the keyboard to the panel: it reacts to keys through `handle(key:)`, not as a responder.
    func handle(key: SettingsKey) {
        content.apply(content.model.key(key))
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// Replaces the rows (the panel opens again) and starts at the first row.
    func reset(model: SettingsPanelModel) {
        content.model = model
        setAccessibilityLabel(Strings.settingsTitle)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// The interface language changed while the panel is open: the rows and the fixed texts are in the new
    /// language, the scroll position and the focus stay.
    func refreshLanguage(rows: [SettingsRow]) {
        content.model.rows = rows
        setAccessibilityLabel(Strings.settingsTitle)
        content.needsDisplay = true
        content.refreshAccessibility()
    }
}

/// An accessibility stand-in for a part of the panel, which is drawn rather than made of views.
private final class PartElement: NSAccessibilityElement {
    var press: (() -> Void)?
    override func accessibilityPerformPress() -> Bool {
        press?()
        return press != nil
    }
}

/// The painted part of the panel and its pointer events.
final class SettingsContentView: NSView {
    var model: SettingsPanelModel
    var onOutcome: ((SettingsOutcome) -> Void)?
    private var elements: [PartElement] = []

    override var isFlipped: Bool { true }

    init(model: SettingsPanelModel) {
        self.model = model
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func apply(_ outcome: SettingsOutcome) {
        if outcome != .none { onOutcome?(outcome) }
    }

    // MARK: Pointer

    private func point(_ event: NSEvent) -> CGPoint { convert(event.locationInWindow, from: nil) }

    private func hit(_ event: NSEvent) -> SettingsPart? {
        let p = point(event)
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
        let p = convert(event.locationInWindow, from: nil)
        model.hot = model.hit(p.x, p.y)
        needsDisplay = true
    }

    #if DEBUG
    /// `--debug-settings-scroll=<points>`: scrolls the rows, to look at a group below the first screen.
    func debugScroll(_ delta: CGFloat) {
        model.scrollBy(delta)
        needsDisplay = true
    }
    #endif

    // MARK: Accessibility

    func refreshAccessibility() {
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    override func accessibilityChildren() -> [Any]? {
        var out: [PartElement] = []
        for entry in model.parts() {
            let part = entry.part
            var rect = entry.rect
            // The pointer treats the value and the next chevron as one target (a click there steps forward, as on
            // Windows); for accessibility the chevron is its own 40 pt button and the value is plain text.
            if case .next(let i) = part, case .stepper = model.rows[i].control {
                let arrow = model.stepperArrowW
                let value = CGRect(x: rect.minX, y: rect.minY, width: rect.width - arrow, height: rect.height)
                out.append(element(role: .staticText, label: model.rows[i].label, value: model.rows[i].selectedLabel, rect: value, part: nil))
                rect = CGRect(x: rect.maxX - arrow, y: rect.minY, width: arrow, height: rect.height)
            }
            var enabled = true
            if case .segment(let i, let j) = part { enabled = !model.rows[i].isDisabled(j) }
            out.append(element(role: role(of: part), label: label(of: part), value: value(of: part), rect: rect, part: part, enabled: enabled))
        }
        // The graphics card has no control to press: it is text to read.
        for (i, row) in model.rows.enumerated() {
            if case .info(let text) = row.control {
                out.append(element(role: .staticText, label: row.label, value: text, rect: model.controlRect(i), part: nil))
            }
        }
        elements = out
        return out
    }

    private func element(role: NSAccessibility.Role, label: String, value: Any?, rect: CGRect, part: SettingsPart?, enabled: Bool = true) -> PartElement {
        let element = PartElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityFrame(screenFrame(of: rect))
        element.setAccessibilityRole(role)
        element.setAccessibilityLabel(label)
        element.setAccessibilityValue(value)
        element.setAccessibilityEnabled(enabled)
        if let part, enabled {
            element.press = { [weak self] in
                guard let self else { return }
                self.apply(self.model.click(part))
                self.needsDisplay = true
            }
        }
        return element
    }

    /// A rectangle of this (flipped) view in screen coordinates. The accessibility frame in parent space does not
    /// know about flipped views and would put every element mirrored top to bottom.
    func screenFrame(of rect: CGRect) -> CGRect {
        let inWindow = convert(rect, to: nil)
        return window?.convertToScreen(inWindow) ?? inWindow
    }

    private func role(of part: SettingsPart) -> NSAccessibility.Role {
        switch part {
        case .toggle: .checkBox
        case .segment: .radioButton
        default: .button
        }
    }

    private func label(of part: SettingsPart) -> String {
        switch part {
        case .close: Strings.settingsClose
        case .segment(let i, let j):
            if case .segmented(let options, _) = model.rows[i].control { "\(model.rows[i].label), \(options[j])" } else { model.rows[i].label }
        case .previous(let i): "\(model.rows[i].label), \(Strings.previousValue)"
        case .next(let i): "\(model.rows[i].label), \(Strings.nextValue)"
        case .toggle(let i): model.rows[i].label
        case .action(let i):
            if case .action(_, let button) = model.rows[i].control { "\(model.rows[i].label), \(button)" } else { model.rows[i].label }
        }
    }

    private func value(of part: SettingsPart) -> Any? {
        switch part {
        case .segment(let i, let j): model.rows[i].selected == j ? 1 : 0
        case .toggle(let i): model.rows[i].selected
        case .previous(let i), .next(let i), .action(let i): model.rows[i].selectedLabel
        case .close: nil
        }
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        drawHeader(ctx, hairline: hairline)
        // The rows scroll under the header: clipped to the area below it.
        ctx.saveGState()
        ctx.clip(to: CGRect(x: 0, y: Theme.settingsHeaderH, width: Theme.settingsW, height: model.viewportHeight))
        for (i, row) in model.rows.enumerated() {
            let top = model.rowTop(i) - model.scroll
            if let heading = row.id.heading {
                let h = row.id.headingHeight
                drawText(
                    Strings.text(heading), in: CGRect(x: Theme.settingsPad, y: top - h, width: Theme.settingsW - 2 * Theme.settingsPad, height: h - 4),
                    font: body, color: Theme.warm, alignment: .left)
            }
            if top < model.height, top + row.height > Theme.settingsHeaderH { drawRow(ctx, i, row, hairline: hairline) }
        }
        let footTop = model.rowTop(model.rows.count) - model.scroll
        drawText(
            Strings.settingsFootnote, in: CGRect(x: Theme.settingsPad, y: footTop + 4, width: Theme.settingsW - 2 * Theme.settingsPad, height: 40),
            font: small, color: Theme.textDim, alignment: .left, wrap: true)
        ctx.restoreGState()
        if model.maxScroll > 0 {
            let viewport = model.viewportHeight
            let h = viewport * viewport / (viewport + model.maxScroll)
            let y = Theme.settingsHeaderH + (viewport - h) * model.scroll / model.maxScroll
            fill(ctx, CGRect(x: Theme.settingsW - 9, y: y, width: 3, height: h), radius: 1.5, Theme.sliderBuffered)
        }
    }

    private var body: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }
    private var small: NSFont { .systemFont(ofSize: Theme.fontSmall, weight: .regular) }
    private var button: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .medium) }

    private func drawHeader(_ ctx: CGContext, hairline: CGFloat) {
        let x = Theme.settingsPad
        drawText(Strings.settingsTitle, in: CGRect(x: x, y: 18, width: 220, height: 36), font: Theme.titleFont, color: Theme.text, alignment: .left)
        let close = SettingsPanelModel.closeRect
        fill(ctx, close, radius: close.height / 2, highlight(.close) ?? Theme.buttonBg)
        stroke(ctx, close, radius: close.height / 2, width: hairline, Theme.buttonBorder)
        drawSymbol(Theme.symbolClose, in: close)
        if model.focusVisible && model.focus == .close { drawFocus(ctx, close, radius: close.height / 2) }
        fill(ctx, CGRect(x: x, y: Theme.settingsHeaderH - 10, width: Theme.settingsW - 2 * x, height: hairline), radius: 0, Theme.buttonBorder)
    }

    private func highlight(_ part: SettingsPart) -> NSColor? {
        if model.pressed == part { return Theme.pressedBg }
        if model.hot == part { return Theme.hoverBg }
        return nil
    }

    private func drawRow(_ ctx: CGContext, _ i: Int, _ row: SettingsRow, hairline: CGFloat) {
        let r = model.controlRect(i)
        let top = model.rowTop(i) - model.scroll
        let focused = model.focusVisible && model.focus == .row(i)
        let radius = Theme.controlRadius
        if case .toggle = row.control {} else {
            drawText(row.label, in: CGRect(x: r.minX, y: top, width: r.width, height: 21), font: body, color: Theme.text, alignment: .left)
            if let hint = row.hint {
                // One line each: the reasons a choice is unavailable come one under the other.
                for (n, line) in hint.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
                    drawText(String(line), in: CGRect(x: r.minX, y: top + 21 + 18 * CGFloat(n), width: r.width, height: 18), font: small, color: Theme.textDim, alignment: .left)
                }
            }
            fill(ctx, r, radius: radius, Theme.buttonBg)
            stroke(ctx, r, radius: radius, width: hairline, Theme.buttonBorder)
            stroke(ctx, r.insetBy(dx: 1, dy: 1), radius: radius - 1, width: 1, NSColor.black.withAlphaComponent(0.15))
            if focused { drawFocus(ctx, r, radius: radius) }
        }
        switch row.control {
        case .toggle(let on): drawToggle(ctx, i, row, on: on, rect: r, top: top, focused: focused, hairline: hairline)
        case .action(let value, let label):
            let b = SettingsPanelModel.actionButton(r)
            drawText(value, in: CGRect(x: r.minX + 14, y: r.minY, width: r.width - b.width - 14, height: r.height), font: button, color: Theme.text, alignment: .left)
            let face = b.insetBy(dx: 4, dy: 4)
            fill(ctx, face, radius: radius - 4, highlight(.action(i)) ?? Theme.buttonBg)
            stroke(ctx, face, radius: radius - 4, width: hairline, Theme.buttonBorder)
            drawText(label, in: b, font: button, color: Theme.text, alignment: .center)
        case .info(let value):
            drawText(value, in: CGRect(x: r.minX + 14, y: r.minY, width: r.width - 28, height: r.height), font: button, color: Theme.text, alignment: .left)
        case .stepper(let options, let selected):
            let arrow = model.stepperArrowW
            for (part, x, symbol) in [
                (SettingsPart.previous(i), r.minX, Theme.symbolChevronLeft),
                (SettingsPart.next(i), r.maxX - arrow, Theme.symbolChevronRight),
            ] {
                let button = CGRect(x: x, y: r.minY, width: arrow, height: r.height)
                fill(ctx, button.insetBy(dx: 4, dy: 4), radius: radius - 4, highlight(part) ?? Theme.buttonBg)
                drawSymbol(symbol, in: button)
            }
            let value = options.indices.contains(selected) ? options[selected] : ""
            drawText(value, in: r.insetBy(dx: arrow, dy: 0), font: button, color: Theme.text, alignment: .center)
        case .segmented(let options, let selected):
            let w = r.width / CGFloat(max(options.count, 1))
            for (j, label) in options.enumerated() {
                let seg = CGRect(x: r.minX + w * CGFloat(j), y: r.minY, width: w, height: r.height)
                let face = seg.insetBy(dx: 3, dy: 3)
                if j == selected {
                    fill(ctx, face.offsetBy(dx: 0, dy: 1.5), radius: radius - 3, NSColor.black.withAlphaComponent(0.30))
                    fill(ctx, face, radius: radius - 3, Theme.selectedBg)
                    wash(ctx, face, radius: radius - 3)
                    rim(ctx, face, radius: radius - 3, hairline: hairline)
                }
                if let bg = highlight(.segment(i, j)) { fill(ctx, face, radius: radius - 3, bg) }
                let color = row.isDisabled(j) ? Theme.textDim.withAlphaComponent(0.45) : (j == selected ? Theme.text : Theme.textDim)
                drawText(label, in: seg, font: button, color: color, alignment: .center)
            }
        }
    }

    private func drawToggle(
        _ ctx: CGContext, _ i: Int, _ row: SettingsRow, on: Bool, rect r: CGRect, top: CGFloat, focused: Bool, hairline: CGFloat
    ) {
        if let bg = highlight(.toggle(i)) {
            fill(ctx, r.insetBy(dx: -8, dy: 0), radius: Theme.controlRadius, bg.faded(0.55))
        }
        drawText(row.label, in: CGRect(x: r.minX, y: top + 8, width: r.width - 64, height: 22), font: body, color: Theme.text, alignment: .left)
        if let hint = row.hint {
            drawText(hint, in: CGRect(x: r.minX, y: top + 29, width: r.width - 64, height: 20), font: small, color: Theme.textDim, alignment: .left)
        }
        let pill = CGRect(x: r.maxX - Theme.switchW, y: r.midY - Theme.switchH / 2, width: Theme.switchW, height: Theme.switchH)
        let rad = pill.height / 2
        if on {
            gradientFill(ctx, pill, radius: rad, colors: [Theme.cream, Theme.warm, Theme.warm, Theme.honey])
        } else {
            fill(ctx, pill, radius: rad, Theme.selectedBg)
        }
        rim(ctx, pill, radius: rad, hairline: hairline)
        let kx = on ? pill.maxX - rad : pill.minX + rad
        let ky = pill.midY
        circle(ctx, x: kx, y: ky + 1, radius: rad - 2, NSColor.black.withAlphaComponent(0.22))
        circle(ctx, x: kx, y: ky, radius: rad - 3, on ? Theme.ink : Theme.text)
        if focused { drawFocus(ctx, pill, radius: rad) }
    }

    // MARK: Drawing helpers

    private func fill(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, _ color: NSColor) {
        PanelPaint.fill(ctx, rect, radius: radius, color)
    }

    private func stroke(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, width: CGFloat, _ color: NSColor) {
        PanelPaint.stroke(ctx, rect, radius: radius, width: width, color)
    }

    private func circle(_ ctx: CGContext, x: CGFloat, y: CGFloat, radius: CGFloat, _ color: NSColor) {
        ctx.setFillColor(color.cgColor)
        ctx.fillEllipse(in: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
    }

    private func gradient(_ colors: [NSColor]) -> CGGradient? {
        let locations = Theme.glassStops.map { CGFloat(truncating: $0) }
        return CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors.map(\.cgColor) as CFArray, locations: locations)
    }

    /// A vertical gradient (top to bottom) at the glass stops, clipped to a rounded rectangle.
    private func gradientFill(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, colors: [NSColor]) {
        guard let gradient = gradient(colors) else { return }
        ctx.saveGState()
        ctx.addPath(CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil))
        ctx.clip()
        ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: rect.minY), end: CGPoint(x: 0, y: rect.maxY), options: [])
        ctx.restoreGState()
    }

    /// The white wash of the glass on a selected segment.
    private func wash(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat) {
        gradientFill(ctx, rect, radius: radius, colors: Theme.glassWash.map { NSColor.white.withAlphaComponent($0) })
    }

    /// The bright hairline edge of amber shapes and selected segments, kept inside the shape.
    private func rim(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, hairline: CGFloat) {
        guard let gradient = gradient(Theme.glassRim.map { NSColor.white.withAlphaComponent($0) }) else { return }
        let w = max(hairline, 0.75)
        let inner = rect.insetBy(dx: w / 2, dy: w / 2)
        let r = max(radius - w / 2, 0)
        ctx.saveGState()
        ctx.addPath(CGPath(roundedRect: inner, cornerWidth: r, cornerHeight: r, transform: nil))
        ctx.setLineWidth(w)
        ctx.replacePathWithStrokedPath()
        ctx.clip()
        ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: rect.minY), end: CGPoint(x: 0, y: rect.maxY), options: [])
        ctx.restoreGState()
    }

    private func drawFocus(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat) {
        PanelPaint.focus(ctx, rect, radius: radius)
    }

    private func drawSymbol(_ name: String, in rect: CGRect) {
        PanelPaint.symbol(name, in: rect)
    }

    private func drawText(
        _ text: String, in rect: CGRect, font: NSFont, color: NSColor, alignment: NSTextAlignment, wrap: Bool = false
    ) {
        PanelPaint.text(text, in: rect, font: font, color: color, alignment: alignment, wrap: wrap)
    }
}
