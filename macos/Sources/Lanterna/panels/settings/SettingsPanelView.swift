import AppKit
import LanternaCore

/// The settings panel: a glass layer (shared recipe, painted once per size) with the title, the rows and the
/// controls drawn on top. Paints what the `PanelBridge` says; the core decides everything else. Port of
/// `SettingsPanel::draw` in `windows/src/panels/settings/settings_panel.rs`. Built on first open, never at launch.
final class SettingsPanelView: GlassPanelView {
    let content: SettingsContentView

    /// What the user did: a changed value or a request to close.
    var onOutcome: ((PanelOutcome) -> Void)? {
        get { content.onOutcome }
        set { content.onOutcome = newValue }
    }

    init(bridge: PanelBridge) {
        let content = SettingsContentView(bridge: bridge)
        self.content = content
        super.init(content: content, accessibilityLabel: content.scene.title)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Gives new rows to the bridge (a new reading, a changed setting, a new language), keeping the scroll and the
    /// keyboard focus, and shows what came of it.
    func update(_ push: (PanelBridge) -> Void) {
        push(content.bridge)
        content.reload()
        setAccessibilityLabel(content.scene.title)
    }

    /// Takes a new height (the window was resized).
    func setHeight(_ height: CGFloat) {
        content.bridge.setHeight(height: Double(height))
        content.reload()
    }

    /// Gives the keyboard to the panel: it reacts to keys through `handle(key:)`, not as a responder.
    func handle(key: PanelKeyInput) { content.handle(key: key) }

    /// The panel opens again, with the rows of a new bridge, and starts at the first row.
    func reset(bridge: PanelBridge) {
        content.reset(bridge: bridge)
        setAccessibilityLabel(content.scene.title)
    }

    #if DEBUG
    /// `--debug-settings-scroll=<points>`: scrolls the rows, to look at a group below the first screen.
    func debugScroll(_ delta: CGFloat) {
        content.bridge.wheel(x: 0, y: 0, delta: Double(delta))
        content.reload()
    }
    #endif
}

/// The painted part of the panel; it paints the items of the scene (`SettingsContentView+Drawing.swift`).
final class SettingsContentView: BridgedPanelContentView {}
