import CoreGraphics
import LanternaCore

/// What a row stands for, apart from how it looks and whether it is checked: used to keep the keyboard on the same row when the
/// list is rebuilt.
enum GearRowKey: Hashable {
    case page(GearPage)
    case action(MenuAction)
}

/// A row of a page of the core (`lanterna_core::menu::gear_page`).
extension GearRow {
    static let dividerHeight: CGFloat = 9

    var isDivider: Bool { kind == .divider }
    var isInteractive: Bool { enabled && !isDivider }
    var height: CGFloat { isDivider ? Self.dividerHeight : Theme.gearRowH }

    var target: GearPage? {
        if case .page(let target, _) = kind { target } else { nil }
    }

    /// The choice a row that opens a page shows on the right; `nil` when there is none to show.
    var valueText: String? {
        if case .page(_, let value) = kind, !value.isEmpty { value } else { nil }
    }

    /// Whether a choice is the one made; `nil` for rows that are not a choice.
    var checkedState: Bool? {
        if case .action(_, let kind, let checked) = kind, kind != .plain { checked } else { nil }
    }

    /// A row that switches something on or off and leaves the panel open: a layer of a 3D model.
    var isSwitch: Bool {
        if case .action(.toggleModelLayer(_), _, _) = kind { true } else { false }
    }

    var key: GearRowKey? {
        switch kind {
        case .page(let target, _): .page(target)
        case .action(let action, _, _): .action(action)
        case .divider: nil
        }
    }
}

extension GearPage {
    var parent: GearPage? { gearPageParent(page: self) }

    /// The icon of the row that opens the page; a page without one lines its label up with the others.
    var icon: MaterialIcon? {
        switch self {
        case .speed: .speed
        case .subtitles: .closedCaption
        case .audio: .graphicEq
        case .chapters: .formatListBulleted
        case .sleep: .bedtime
        case .rotate: .rotateRight
        case .view360: .view360
        case .slideshowInterval: .timer
        case .root, .secondarySubtitles: nil
        }
    }
}

/// What the pointer can be on.
enum GearPart: Equatable {
    case back
    case item(Int)
}

/// Where the keyboard can be: the Back row of a sub-page, or a row.
typealias GearStop = GearPart

enum GearKey: Equatable {
    case up, down, left, right, back, escape
    case tab(backwards: Bool)
    case activate
    case scroll(PanelScrollKey)
}

/// What the panel asks its owner to do after a click or a key.
enum GearOutcome: Equatable {
    case none
    case close
    /// The page changed: the accessibility tree is new.
    case navigated
    /// A choice was made: run it, then close.
    case pick(MenuAction)
    /// A switch was flipped: run it, keep the panel open and list the new state in place.
    case `switch`(MenuAction)
}

enum GearRefresh: Equatable {
    case unchanged
    case updated
    case structureChanged
}

/// The state and layout of the gear panel, in panel coordinates (origin top left): the pages, the rows, the
/// keyboard stop, the scrolling and the hit test. Port of `GearPanel` in `core/src/panels/gear.rs`;
/// the view only paints it.
struct GearPanelModel: PanelPointerModel {
    static let headerTop: CGFloat = 4
    static let headerGap: CGFloat = 4
    static let rowRadius: CGFloat = 10

    private(set) var view = GearPage.root
    private(set) var title: String?
    private(set) var items: [GearRow] = []
    /// The load of the file the panel was opened for; the panel is stale once another file is loaded.
    let loadID: Int64?
    private var offsets: [CGFloat] = [0]
    private(set) var maxHeight: CGFloat
    /// `Theme.gearW`, or less in a window too narrow for it (the core's `gearWidth`).
    var width = Theme.gearW
    private(set) var scroll: CGFloat = 0
    var hot: GearPart?
    var pressed: GearPart?
    private(set) var focus = GearStop.item(0)
    var focusVisible: Bool

    init(state: MenuState, maxHeight: CGFloat, focusVisible: Bool) {
        self.maxHeight = max(maxHeight, 0)
        self.focusVisible = focusVisible
        loadID = state.loadId
        let built = Self.build(.root, state)
        title = built.title
        setItems(built.rows)
        focus = defaultFocus(child: nil)
        scrollToFocus()
    }

    /// Whether the open file changed or closed since the panel was opened.
    func isStale(current: Int?) -> Bool { loadID != current.map(Int64.init) }

    // MARK: Layout

    var viewTop: CGFloat {
        view == .root ? Theme.gearPad : Self.headerTop + Theme.gearRowH + 1 + Self.headerGap
    }

    var contentHeight: CGFloat { viewTop + (offsets.last ?? 0) + Theme.gearPad }
    var height: CGFloat { max(min(contentHeight, maxHeight), 0) }
    var viewportHeight: CGFloat { max(height - viewTop - Theme.gearPad, 0) }
    var maxScroll: CGFloat { max(contentHeight - height, 0) }

    mutating func setMaxHeight(_ new: CGFloat) {
        let new = max(new, 0)
        guard new != maxHeight else { return }
        maxHeight = new
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
        scrollToFocus()
    }

    mutating func scrollBy(_ delta: CGFloat) {
        scroll = PanelScroll.clamped(scroll + delta, maximum: maxScroll)
    }

    private mutating func scrollKey(_ key: PanelScrollKey) {
        scroll = PanelScroll.position(after: key, from: scroll, maximum: maxScroll, viewport: viewportHeight, line: Self.wheelStep)
    }

    /// How far a line key or a page's overlap moves.
    static let wheelStep: CGFloat = 48

    var backRect: CGRect? {
        view == .root ? nil : CGRect(x: Theme.gearPad, y: Self.headerTop, width: width - 2 * Theme.gearPad, height: Theme.gearRowH)
    }

    func itemRect(_ index: Int) -> CGRect {
        CGRect(
            x: Theme.gearPad, y: viewTop + offsets[index] - scroll, width: width - 2 * Theme.gearPad,
            height: items.indices.contains(index) ? items[index].height : 0)
    }

    /// The part of row `index` inside the scroll viewport, or `nil` when it is scrolled out of sight.
    func visibleItemRect(_ index: Int) -> CGRect? {
        guard items.indices.contains(index), !items[index].isDivider else { return nil }
        let r = itemRect(index)
        let top = max(r.minY, viewTop)
        let bottom = min(r.maxY, height - Theme.gearPad)
        return bottom > top ? CGRect(x: r.minX, y: top, width: r.width, height: bottom - top) : nil
    }

    func hit(_ x: CGFloat, _ y: CGFloat) -> GearPart? {
        if let back = backRect, back.contains(CGPoint(x: x, y: y)) { return .back }
        guard y >= viewTop, y < height - Theme.gearPad else { return nil }
        let i = max(Self.partitionPoint(offsets) { $0 <= y - viewTop + scroll } - 1, 0)
        guard items.indices.contains(i), items[i].isInteractive, itemRect(i).contains(CGPoint(x: x, y: y)) else { return nil }
        return .item(i)
    }

    /// The rows that can show in the viewport, scrolled partly or fully into it.
    var visibleRange: Range<Int> {
        let start = max(Self.partitionPoint(offsets) { $0 <= scroll } - 1, 0)
        let end = Self.partitionPoint(offsets) { $0 < scroll + viewportHeight }
        return start..<max(min(end, items.count), start)
    }

    /// The first index whose element does not satisfy `belongs` (the elements that do come first).
    private static func partitionPoint(_ values: [CGFloat], _ belongs: (CGFloat) -> Bool) -> Int {
        var low = 0, high = values.count
        while low < high {
            let mid = (low + high) / 2
            if belongs(values[mid]) { low = mid + 1 } else { high = mid }
        }
        return low
    }

    // MARK: Content

    private mutating func setItems(_ new: [GearRow]) {
        offsets = [0]
        var total: CGFloat = 0
        for item in new {
            total += item.height
            offsets.append(total)
        }
        items = new
    }

    /// A page for the current state, or its parent when nothing leads to the page any more.
    static func build(_ page: GearPage, _ s: MenuState) -> GearContent {
        Strings.handOverTexts()
        return gearContent(page: page, state: s)
    }

    // MARK: Refresh

    /// Takes the new state: the rows are rebuilt, the keyboard stays on the same row when it still exists, and a page
    /// that no longer applies gives way to its parent.
    mutating func refresh(_ state: MenuState) -> GearRefresh {
        let built = Self.build(view, state)
        if built.page != view {
            switchView(built.page, state, focusChild: view)
            return .structureChanged
        }
        if built.title == title, built.rows == items { return .unchanged }
        let structureChanged = items.count != built.rows.count || zip(items, built.rows).contains { $0.key != $1.key }
        let previousFocus = focus
        let focusedKey: GearRowKey? = if case .item(let i) = focus, items.indices.contains(i) { items[i].key } else { nil }
        let old = items
        let sameTarget = { (part: GearPart) -> Bool in
            switch part {
            case .back: return true
            case .item(let i):
                guard old.indices.contains(i), built.rows.indices.contains(i) else { return false }
                return built.rows[i].isInteractive && old[i].key == built.rows[i].key && old[i].label == built.rows[i].label
            }
        }
        hot = hot.flatMap { sameTarget($0) ? $0 : nil }
        pressed = pressed.flatMap { sameTarget($0) ? $0 : nil }
        title = built.title
        setItems(built.rows)
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
        if let focusedKey {
            focus = items.firstIndex { $0.key == focusedKey && $0.isInteractive }.map(GearStop.item) ?? defaultFocus(child: nil)
        }
        if focusVisible, structureChanged || focus != previousFocus { scrollToFocus() }
        return structureChanged ? .structureChanged : .updated
    }

    // MARK: Pages

    mutating func switchView(_ new: GearPage, _ state: MenuState, focusChild: GearPage?) {
        let built = Self.build(new, state)
        view = new
        title = built.title
        setItems(built.rows)
        scroll = 0
        hot = nil
        pressed = nil
        focus = defaultFocus(child: focusChild)
        scrollToFocus()
    }

    mutating func openSubpanel(_ target: GearPage, _ state: MenuState) {
        switchView(target, state, focusChild: nil)
    }

    /// Goes to the parent page (the row that opened this one gets the keyboard back); `false` at the root.
    mutating func goBack(_ state: MenuState) -> Bool {
        guard let parent = view.parent else { return false }
        switchView(parent, state, focusChild: view)
        return true
    }

    // MARK: Keyboard

    /// Where the keyboard starts on a page: the row that opened the page just left, else the checked row of a
    /// sub-page, else the first row that can be used.
    private func defaultFocus(child: GearPage?) -> GearStop {
        if let child, let i = items.firstIndex(where: { $0.isInteractive && $0.target == child }) { return .item(i) }
        if view != .root, let i = items.firstIndex(where: { $0.isInteractive && $0.checkedState == true }) { return .item(i) }
        if let i = items.firstIndex(where: \.isInteractive) { return .item(i) }
        return view == .root ? .item(0) : .back
    }

    private func isValid(_ stop: GearStop) -> Bool {
        switch stop {
        case .back: view != .root
        case .item(let i): items.indices.contains(i) && items[i].isInteractive
        }
    }

    /// The stops Tab and the arrows cycle through: Back (on a sub-page), then the rows that can be used.
    var stops: [GearStop] {
        (view == .root ? [] : [GearStop.back]) + items.indices.filter { items[$0].isInteractive }.map(GearStop.item)
    }

    private mutating func scrollToFocus() {
        guard case .item(let i) = focus, items.indices.contains(i) else { return }
        let top = viewTop + offsets[i]
        let bottom = top + items[i].height
        let viewBottom = height - Theme.gearPad
        if top - scroll < viewTop {
            scroll = top - viewTop
        } else if bottom - scroll > viewBottom {
            scroll = bottom - viewBottom
        }
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
    }

    private mutating func moveFocus(_ delta: Int) {
        let all = stops
        guard !all.isEmpty else { return }
        let at = all.firstIndex(of: focus) ?? 0
        focus = all[((at + delta) % all.count + all.count) % all.count]
        focusVisible = true
        scrollToFocus()
    }

    /// Puts the keyboard on `stop` (assistive technology moved there); `false` when it cannot take it.
    mutating func focusStop(_ stop: GearStop) -> Bool {
        guard isValid(stop) else { return false }
        focus = stop
        focusVisible = true
        scrollToFocus()
        return true
    }

    private mutating func activate(_ stop: GearStop, _ state: MenuState) -> GearOutcome {
        switch stop {
        case .back:
            return goBack(state) ? .navigated : .none
        case .item(let i):
            guard items.indices.contains(i), items[i].isInteractive else { return .none }
            switch items[i].kind {
            case .page(let target, _):
                openSubpanel(target, state)
                return .navigated
            case .action(let action, _, _): return items[i].isSwitch ? .switch(action) : .pick(action)
            case .divider: return .none
            }
        }
    }

    mutating func click(_ part: GearPart, _ state: MenuState) -> GearOutcome {
        focusVisible = false
        switch part {
        case .back: return activate(.back, state)
        case .item(let i):
            guard items.indices.contains(i), items[i].isInteractive else { return .none }
            focus = .item(i)
            return activate(.item(i), state)
        }
    }

    mutating func key(_ key: GearKey, _ state: MenuState) -> GearOutcome {
        focusVisible = true
        switch key {
        case .scroll(let scrollKey):
            self.scrollKey(scrollKey)
            return .none
        case .escape: return goBack(state) ? .navigated : .close
        case .left, .back: return goBack(state) ? .navigated : .none
        case .right where focus == .back: return .none
        case .right, .activate: return activate(focus, state)
        case .up:
            moveFocus(-1)
            return .none
        case .down:
            moveFocus(1)
            return .none
        case .tab(let backwards):
            moveFocus(backwards ? -1 : 1)
            return .none
        }
    }
}
