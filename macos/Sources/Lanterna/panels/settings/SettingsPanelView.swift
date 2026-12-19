import AppKit

/// The settings panel: a glass layer (shared recipe, painted once per size) with the title, the rows and the
/// controls drawn on top. Paints `SettingsPanelModel`; the model decides everything else. Port of
/// `SettingsPanel::draw` in `windows/src/panels/settings/settings_panel.rs`. Built on first open, never at launch.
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
final class PartElement: NSAccessibilityElement {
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
    var elements: [PartElement] = []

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

}
