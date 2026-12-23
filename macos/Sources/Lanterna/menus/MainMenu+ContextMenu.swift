import AppKit
import LanternaCore
import UniformTypeIdentifiers

extension MainMenu {
    /// The right-click menu on the video, built from the same model as the submenus above.
    func makeContextMenu() -> NSMenu {
        let menu = NSMenu()
        recents.refresh()
        var state = menuState(withRecents: true)
        controls.checkRememberedDevice()
        state.audioDevices = player()?.audioDevices() ?? []
        fill(menu, MenuModel.contextMenu(state))
        return menu
    }

    func fill(_ menu: NSMenu, _ entries: [MenuEntry]) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        for entry in entries { menu.addItem(item(for: entry)) }
    }

    func item(for entry: MenuEntry) -> NSMenuItem {
        switch entry {
        case .separator:
            return .separator()
        case .item(let action, _, _, let chord, _, let checked, let enabled):
            let key = chord.map { MenuKey($0) }
            let item = ActionItem(title: entry.shownTitle, action: #selector(runMenuAction(_:)), keyEquivalent: key?.key ?? "")
            item.menuAction = action
            item.target = self
            item.state = checked ? .on : .off
            item.isEnabled = enabled
            item.entryEnabled = enabled
            if let key { item.keyEquivalentModifierMask = key.modifiers }
            return item
        case .submenu(let title, let enabled, let items):
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let sub = NSMenu(title: title)
            fill(sub, items)
            item.submenu = sub
            item.isEnabled = enabled
            return item
        }
    }

    func label(_ track: Track) -> String {
        Strings.trackLabel(title: track.title, lang: track.lang, id: track.id)
    }
}
