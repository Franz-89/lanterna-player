import Foundation
import LanternaCore

/// What the pointer or the keyboard can be on in the playlist panel.
enum PlaylistPart: Equatable {
    case close
    case file(Int)
}

/// A key the playlist panel reads. Tab moves between the two stops (the close button and the list).
enum PlaylistKey: Equatable {
    case line(Int), page(Int), home, end
    case tab(backwards: Bool)
    case activate
}

/// The state and layout of the playlist panel, in panel coordinates (origin top left). Port of `PlaylistPanel` in
/// `windows/src/panels/playlist/playlist_panel.rs`; the view only paints it.
struct PlaylistPanelModel {
    static let rowHeight: CGFloat = 34

    private(set) var width: CGFloat
    private(set) var height: CGFloat
    private(set) var paths: [String]
    private(set) var names: [String]
    /// The row of the file that is playing.
    private(set) var current = 0
    /// The row the keyboard is on; the panel scrolls to keep it in view.
    private var selection = 0
    var focus = PlaylistPart.close
    var focusVisible = false
    var hot: PlaylistPart?
    var pressed: PlaylistPart?
    private(set) var scroll: CGFloat = 0

    /// The panel is as wide as the settings, or as the window allows.
    static func width(forClient client: CGFloat) -> CGFloat {
        min(Theme.settingsW, max(client - 2 * Theme.settingsInset, 0))
    }

    init(width: CGFloat, height: CGFloat, paths: [String], current: Int) {
        self.width = width
        self.height = height
        self.paths = []
        names = []
        _ = replace(paths: paths, current: current)
    }

    /// Takes a new playlist or position. Returns whether anything changed.
    @discardableResult
    mutating func replace(paths new: [String], current newCurrent: Int) -> Bool {
        let newCurrent = min(max(newCurrent, 0), max(new.count - 1, 0))
        if paths == new, current == newCurrent { return false }
        names = new.map { episodeLabel(path: $0) ?? ($0 as NSString).lastPathComponent }
        paths = new
        current = newCurrent
        selection = newCurrent
        if focus != .close || !focusVisible { focus = paths.isEmpty ? .close : .file(newCurrent) }
        hot = nil
        // A click that began in the previous order must not activate a different item on release.
        if let held = pressed, held != .close { pressed = nil }
        revealSelection()
        return true
    }

    mutating func setSize(width newWidth: CGFloat, height newHeight: CGFloat) {
        guard (newWidth, newHeight) != (width, height) else { return }
        width = newWidth
        height = newHeight
        revealSelection()
    }

    func path(at index: Int) -> String? { paths.indices.contains(index) ? paths[index] : nil }

    var closeRect: CGRect {
        CGRect(x: max(width - Theme.settingsPad - 36, 0), y: 18, width: 36, height: 36)
    }

    var listRect: CGRect {
        let pad = Theme.settingsPad, top = Theme.settingsHeaderH
        return CGRect(x: pad, y: top, width: max(width - 2 * pad, 0), height: max(height - top - 12, 0))
    }

    func rowRect(_ index: Int) -> CGRect {
        let list = listRect
        return CGRect(x: list.minX, y: list.minY + CGFloat(index) * Self.rowHeight - scroll, width: list.width, height: Self.rowHeight)
    }

    /// Bounds of the visible part of a row, for hit testing and accessibility.
    func visibleRowRect(_ index: Int) -> CGRect? {
        let list = listRect, row = rowRect(index)
        let top = max(row.minY, list.minY), bottom = min(row.maxY, list.maxY)
        return paths.indices.contains(index) && bottom > top ? CGRect(x: row.minX, y: top, width: row.width, height: bottom - top) : nil
    }

    func hit(_ x: CGFloat, _ y: CGFloat) -> PlaylistPart? {
        let point = CGPoint(x: x, y: y)
        if closeRect.contains(point) { return .close }
        let list = listRect
        guard list.contains(point) else { return nil }
        let index = Int((y - list.minY + scroll) / Self.rowHeight)
        return paths.indices.contains(index) ? .file(index) : nil
    }

    var maxScroll: CGFloat { max(CGFloat(paths.count) * Self.rowHeight - listRect.height, 0) }

    mutating func scrollBy(_ amount: CGFloat) {
        scroll = PanelScroll.clamped(scroll + amount, maximum: maxScroll)
    }

    private mutating func revealSelection() {
        let top = CGFloat(selection) * Self.rowHeight
        let first = min(top + Self.rowHeight - listRect.height, top)
        scroll = min(max(scroll, first), top)
        scroll = min(scroll, maxScroll)
    }

    @discardableResult
    mutating func focus(_ part: PlaylistPart) -> Bool {
        if case .file(let index) = part {
            guard paths.indices.contains(index) else { return false }
            selection = index
            revealSelection()
        }
        focus = part
        focusVisible = true
        return true
    }

    /// A key: moves the focus, and returns the part to activate for Return and Space.
    mutating func key(_ key: PlaylistKey) -> PlaylistPart? {
        let last = max(paths.count - 1, 0)
        let page = max(Int((listRect.height / Self.rowHeight).rounded(.down)), 1)
        let index: Int
        switch key {
        case .tab(let backwards):
            // Two stops, in reading order: the close button, then the list.
            let stop = focus == .close ? 0 : 1
            var next = (stop + (backwards ? -1 : 1)) % 2
            if next < 0 { next += 2 }
            focus(next == 1 && !paths.isEmpty ? .file(selection) : .close)
            return nil
        case .activate:
            focus(focus)
            return focus
        case .line(let step): index = selection + step
        case .page(let step): index = selection + step * page
        case .home: index = 0
        case .end: index = last
        }
        focus(.file(min(max(index, 0), last)))
        return nil
    }
}
