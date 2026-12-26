import AppKit
import LanternaCore
import UniformTypeIdentifiers

extension MainMenu {
    /// The right-click menu on the video, built from the same model as the submenus above.
    func makeContextMenu() -> NSMenu {
        let menu = NSMenu()
        recents.refresh()
        // A right click is not something done for casting: before the first search it must not make macOS ask about
        // the local network, so the search then waits for the Cast submenu (`menuWillOpen`).
        let searches = controls.cast.maySearchUnasked
        if searches { controls.cast.searchBeforeMenu(fromButton: false) }
        var state = menuState(withRecents: true)
        controls.checkRememberedDevice()
        state.audioDevices = player()?.audioDevices() ?? []
        fill(menu, MenuModel.contextMenu(state))
        contextCastMenu = searches ? nil : menu.items.first { $0.title == Strings.text(.menuCast) }?.submenu
        contextCastMenu?.delegate = self
        return menu
    }

    /// The Cast submenu of the menu bar, or that of the context menu when no search ran before it: opening it asks
    /// for TVs.
    func menuWillOpen(_ menu: NSMenu) {
        if menu === castMenu || menu === contextCastMenu { controls.cast.searchBeforeMenu(fromButton: false) }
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
