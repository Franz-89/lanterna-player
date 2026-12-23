import AppKit
import LanternaCore

extension SettingsController {
    /// The "Scorciatoie da tastiera" entries: shows the shortcuts panel (over the settings or the About panel when open).
    func openShortcuts() {
        guard let host else { return }
        if isOpen, content == .shortcuts { return }
        let client = host.bounds.size
        let model = ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all, modelOpen: modelOpen()), width: ShortcutsPanelModel.width(forClient: client.width),
            height: SettingsLayout.panelFrame(client: client).height, measure: ShortcutsPanelView.measure)
        presentPanel(
            .shortcuts, in: host, slot: \.shortcutsPanel,
            make: {
                let view = ShortcutsPanelView(model: model)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(model: model) })
    }

    /// The panel's lines depend on the language: make the model again for the open panel.
    func rebuildShortcuts() {
        guard let host, let view = shortcutsPanel else { return }
        let client = host.bounds.size
        view.reset(model: ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all, modelOpen: modelOpen()), width: ShortcutsPanelModel.width(forClient: client.width),
            height: SettingsLayout.panelFrame(client: client).height, measure: ShortcutsPanelView.measure))
        place(view)
    }


    func handleShortcutsKey(_ event: NSEvent) -> Bool {
        guard let shortcuts = shortcutsPanel else { return false }
        switch event.keyCode {
        case 53, 122: close()
        case 48: shortcuts.handle(key: .tab(backwards: event.modifierFlags.contains(.shift)))
        case 123: shortcuts.handle(key: .left)
        case 124: shortcuts.handle(key: .right)
        case 125: shortcuts.handle(key: .down)
        case 126: shortcuts.handle(key: .up)
        case 49, 36, 76: shortcuts.handle(key: .activate)
        case 116: shortcuts.handle(scroll: .page(-1))
        case 121: shortcuts.handle(scroll: .page(1))
        case 115: shortcuts.handle(scroll: .home)
        case 119: shortcuts.handle(scroll: .end)
        default: return false
        }
        return true
    }

    private func apply(_ outcome: ShortcutsOutcome) {
        if outcome == .close { close() }
    }
}
