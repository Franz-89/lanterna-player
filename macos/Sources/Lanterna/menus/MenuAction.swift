import AppKit
import LanternaCore

/// The menus of the core (`lanterna_core::menu`) in the interface language: what they list, in which order, and what is on,
/// checked or greyed. The right-click menu and the menus of the menu bar show the same lists.
enum MenuModel {
    static func contextMenu(_ state: MenuState) -> [MenuEntry] {
        Strings.handOverTexts()
        return contextMenuEntries(state: state)
    }

    static func part(_ part: MenuPart, _ state: MenuState) -> [MenuEntry] {
        Strings.handOverTexts()
        return menuPartEntries(part: part, state: state)
    }

    static func cast(_ state: CastMenuState) -> [MenuEntry] {
        Strings.handOverTexts()
        return castMenuEntries(state: state)
    }
}

extension MenuEntry {
    /// The title as the menu shows it, with what is said after it: "Opening  (01:05)".
    var shownTitle: String {
        switch self {
        case .item(_, let title, let detail?, _, _, _, _): "\(title)  (\(detail))"
        case .item(_, let title, _, _, _, _, _), .submenu(let title, _, _): title
        case .separator: ""
        }
    }
}

extension MenuState {
    /// Nothing open.
    init() { self = emptyMenuState() }
}

extension SleepMenuState {
    init() { self.init(setting: .off, minutesLeft: nil, action: .pause) }
}

extension AspectChoice {
    /// Width / height to force, `nil` for the file's own.
    var ratio: Double? { aspectChoiceRatio(choice: self) }

    var label: String {
        Strings.handOverTexts()
        return aspectChoiceLabel(choice: self)
    }
}

/// A key shown on a menu item, taken from the core's keyboard table so that the menu and the shortcuts panel say
/// the same thing. A bare key has no modifier (AppKit would default to ⌘).
struct MenuKey: Equatable {
    var key: String
    var modifiers: NSEvent.ModifierFlags

    init(key: String, modifiers: NSEvent.ModifierFlags = []) {
        self.key = key
        self.modifiers = modifiers
    }

    init(_ chord: KeyChord) { self.init(key: chord.menuKey, modifiers: chord.modifiers) }

    /// The hint of "Mark intro start here": the shortcut marks the start, then the end.
    static var markIntro: MenuKey? { commandChord(command: .markIntro, scope: .timed).map(MenuKey.init) }

    /// The key of a menu command, `nil` when the table gives it none.
    static func of(_ command: MenuCommand) -> MenuKey? {
        command.keyCommand.flatMap { menuBarChord(command: $0) }.map(MenuKey.init)
    }
}

extension MenuCommand {
    /// The command of the keyboard table that does what the item does, for the items that have a key.
    var keyCommand: Command? {
        switch self {
        case .playPause: .togglePause
        case .seekForward: .seekStep(1)
        case .seekBack: .seekStep(-1)
        case .nextChapter: .nextChapter
        case .previousChapter: .previousChapter
        case .speedUp: .speedStep(1)
        case .speedDown: .speedStep(-1)
        case .speedReset: .speedReset
        case .volumeUp: .volumeStep(1)
        case .volumeDown: .volumeStep(-1)
        case .cycleRepeat: .cycleRepeat
        case .repeatAb: .repeatAb
        case .playlist: .showPlaylist
        case .fillScreen: .toggleFillScreen
        case .resetView: .resetView
        case .pictureInPicture: .togglePip
        case .fullscreen: .toggleFullscreen
        case .screenshot: .screenshot
        case .statistics: .showStatistics
        case .open: .openFile
        case .openAddress: .openAddress
        case .settings: .openSettings
        case .shortcuts: .showShortcuts
        case .close: .closeWindow
        default: nil
        }
    }
}
