import AppKit

/// The settings panel: a glass layer (shared recipe, painted once per size) with the title, the rows and the
/// controls drawn on top. Paints `SettingsPanelModel`; the model decides everything else. Port of
/// `SettingsPanel::draw` in `windows/src/panels/settings/settings_panel.rs`. Built on first open, never at launch.
final class SettingsPanelView: GlassPanelView {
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

    init(model: SettingsPanelModel) {
        let content = SettingsContentView(model: model)
        self.content = content
        super.init(content: content, accessibilityLabel: model.title)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Shows new readings in the rows of the statistics, without moving what the user is looking at.
    func setRows(_ rows: [SettingsRow]) {
        guard content.model.rows != rows else { return }
        content.model.setRows(rows)
        content.needsDisplay = true
        content.refreshAccessibility()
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
        setAccessibilityLabel(model.title)
        content.needsDisplay = true
        content.refreshAccessibility()
    }

    /// The interface language changed while the panel is open: the rows and the fixed texts are in the new
    /// language, the scroll position and the focus stay.
    func refreshLanguage(rows: [SettingsRow]) {
        content.model.rows = rows
        setAccessibilityLabel(content.model.title)
        content.needsDisplay = true
        content.refreshAccessibility()
    }
}

/// The painted part of the panel and its pointer events.
final class SettingsContentView: PaintedPanelContentView<SettingsPanelModel> {
    var onOutcome: ((SettingsOutcome) -> Void)?
    var elements: [ActionAccessibilityElement] = []

    func apply(_ outcome: SettingsOutcome) {
        if outcome != .none { onOutcome?(outcome) }
    }

    // MARK: Pointer

    override func activate(_ part: SettingsPart) { apply(model.click(part)) }
    override var refreshesAccessibilityAfterRelease: Bool { true }
    override var refreshesAccessibilityAfterScroll: Bool { false }

    #if DEBUG
    /// `--debug-settings-scroll=<points>`: scrolls the rows, to look at a group below the first screen.
    func debugScroll(_ delta: CGFloat) {
        model.scrollBy(delta)
        needsDisplay = true
    }
    #endif

}
