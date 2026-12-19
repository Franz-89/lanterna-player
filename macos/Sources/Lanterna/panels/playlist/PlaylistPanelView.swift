import AppKit

/// An accessibility stand-in for a part of the panel, which is drawn rather than made of views.
private final class PlaylistElement: NSAccessibilityElement {
    var press: (() -> Void)?
    override func accessibilityPerformPress() -> Bool {
        press?()
        return press != nil
    }
}

/// What the panel asks its owner to do.
enum PlaylistOutcome: Equatable {
    case none
    case close
    /// Play the row `index`, which holds `path` (the owner ignores a row that went stale).
    case play(index: Int, path: String)
}

/// The playlist panel: the same glass layer as the settings, a title, a close button and the files of the
/// playlist with the one that is playing highlighted. Paints `PlaylistPanelModel`; the model decides everything
/// else. Port of `PlaylistPanel::draw` in `windows/src/panels/playlist/playlist_panel.rs`. Built on first open, never at launch.
final class PlaylistPanelView: NSView {
    private let glass = GlassLayer(tint: Theme.settingsBg, radius: Theme.settingsRadius)
    let content: PlaylistContentView

    var onOutcome: ((PlaylistOutcome) -> Void)? {
        get { content.onOutcome }
        set { content.onOutcome = newValue }
    }

    var model: PlaylistPanelModel {
        get { content.model }
        set { content.model = newValue }
    }

    override var isFlipped: Bool { true }

    init(model: PlaylistPanelModel) {
        content = PlaylistContentView(model: model)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        addSubview(content)
        content.autoresizingMask = [.width, .height]
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(Strings.text(.playlistTitle))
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

    func setSize(width: CGFloat, height: CGFloat) {
        content.model.setSize(width: width, height: height)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    func handle(key: PlaylistKey) {
        if let part = content.model.key(key) { content.apply(part) }
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// The playlist or the playing file changed: shown again, keeping a press that is still valid.
    func update(paths: [String], current: Int) {
        guard content.model.replace(paths: paths, current: current) else { return }
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// Replaces the content (the panel opens again).
    func reset(model: PlaylistPanelModel) {
        content.model = model
        refreshLanguage()
    }

    func refreshLanguage() {
        setAccessibilityLabel(Strings.text(.playlistTitle))
        content.needsDisplay = true
        content.refreshAccessibility()
    }
}

/// The painted part of the panel and its pointer events.
final class PlaylistContentView: NSView {
    var model: PlaylistPanelModel
    var onOutcome: ((PlaylistOutcome) -> Void)?
    private var elements: [PlaylistElement] = []

    private var bodyFont: NSFont { .systemFont(ofSize: Theme.fontBody, weight: .regular) }

    override var isFlipped: Bool { true }

    init(model: PlaylistPanelModel) {
        self.model = model
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// Runs a part: the close button closes; a row other than the playing one is played.
    func apply(_ part: PlaylistPart) {
        switch part {
        case .close: onOutcome?(.close)
        case .file(let index):
            guard index != model.current, let path = model.path(at: index) else { return }
            onOutcome?(.play(index: index, path: path))
        }
    }

    // MARK: Pointer

    private func hit(_ event: NSEvent) -> PlaylistPart? {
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
        model.focusVisible = false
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
        let part = hit(event)
        model.hot = part
        if part == pressed {
            model.focus(pressed)
            model.focusVisible = false
            apply(pressed)
        }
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
        var out: [PlaylistElement] = []
        let close = element(role: .button, label: Strings.text(.playlistClose), rect: model.closeRect)
        close.press = { [weak self] in self?.apply(.close) }
        out.append(close)
        for index in model.names.indices {
            guard let rect = model.visibleRowRect(index) else { continue }
            let row = element(role: .button, label: model.names[index], rect: rect)
            row.setAccessibilitySelected(index == model.current)
            row.press = { [weak self] in self?.apply(.file(index)) }
            out.append(row)
        }
        elements = out
        return out
    }

    private func element(role: NSAccessibility.Role, label: String, rect: CGRect) -> PlaylistElement {
        let element = PlaylistElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityFrame(screenFrame(of: rect))
        element.setAccessibilityRole(role)
        element.setAccessibilityLabel(label)
        element.setAccessibilityEnabled(true)
        return element
    }

    /// A rectangle of this (flipped) view in screen coordinates.
    func screenFrame(of rect: CGRect) -> CGRect {
        let inWindow = convert(rect, to: nil)
        return window?.convertToScreen(inWindow) ?? inWindow
    }

    // MARK: Drawing

    private func highlight(_ part: PlaylistPart) -> NSColor? {
        if model.pressed == part { return Theme.pressedBg }
        if model.hot == part { return Theme.hoverBg }
        return nil
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        let w = model.width, x = Theme.settingsPad
        PanelPaint.text(
            Strings.text(.playlistTitle), in: CGRect(x: x, y: 18, width: max(w - 2 * x - 44, 0), height: 36), font: Theme.titleFont,
            color: Theme.text, alignment: .left)
        let close = model.closeRect
        PanelPaint.fill(ctx, close, radius: close.height / 2, highlight(.close) ?? Theme.buttonBg)
        PanelPaint.stroke(ctx, close, radius: close.height / 2, width: hairline, Theme.buttonBorder)
        PanelPaint.symbol(Theme.symbolClose, in: close)
        if model.focusVisible, model.focus == .close { PanelPaint.focus(ctx, close, radius: close.height / 2) }

        let list = model.listRect
        PanelPaint.fill(ctx, CGRect(x: list.minX, y: list.minY - 10, width: list.width, height: hairline), radius: 0, Theme.buttonBorder)
        let rowH = PlaylistPanelModel.rowHeight
        let first = Int((model.scroll / rowH).rounded(.down))
        let end = min(Int(((model.scroll + list.height) / rowH).rounded(.up)), model.names.count)
        ctx.saveGState()
        ctx.clip(to: list)
        if first < end {
            for i in first..<end {
                let r = model.rowRect(i).insetBy(dx: 1, dy: 2)
                let part = PlaylistPart.file(i)
                let current = i == model.current
                if current {
                    PanelPaint.fill(ctx, r, radius: 7, Theme.warm.withAlphaComponent(0.16))
                    PanelPaint.fill(ctx, CGRect(x: r.minX + 3, y: r.minY + 6, width: 2, height: r.height - 12), radius: 1, Theme.warm)
                }
                if let color = highlight(part) { PanelPaint.fill(ctx, r, radius: 7, color) }
                PanelPaint.text(
                    model.names[i], in: CGRect(x: r.minX + 12, y: r.minY, width: max(r.width - 24, 0), height: r.height),
                    font: bodyFont, color: current ? Theme.warm : Theme.text, alignment: .left)
                if model.focusVisible, model.focus == part { PanelPaint.focus(ctx, r, radius: 7) }
            }
        }
        ctx.restoreGState()
        let max = model.maxScroll
        if max > 0, list.height > 0 {
            let h = min(Swift.max(list.height * list.height / (list.height + max), Swift.min(12, list.height)), list.height)
            let y = list.minY + (list.height - h) * model.scroll / max
            PanelPaint.fill(ctx, CGRect(x: w - 10, y: y, width: 3, height: h), radius: 1.5, Theme.sliderBuffered)
        }
    }
}
