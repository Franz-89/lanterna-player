import CoreGraphics
import LanternaCore

/// The pages of the gear panel: the root list and the sub-pages it opens in place.
enum GearView: Equatable {
    case root, speed, subtitles, secondarySubtitles, audio, chapters, sleep
    /// The pages of a picture: its rotation, its 360 mode and the slideshow interval.
    case rotate, view360, slideshowInterval

    /// The page Back and Esc return to.
    var parent: GearView? {
        switch self {
        case .root: nil
        case .secondarySubtitles: .subtitles
        default: .root
        }
    }
}

enum GearItemKind: Equatable {
    /// A row that opens a sub-page, with the choice made there as its value.
    case subpanel(target: GearView, icon: MaterialIcon?, value: String)
    /// A row that does something; a radio row shows a check mark while it is the choice.
    case action(action: MenuAction, radio: Bool, checked: Bool)
    case divider
}

/// What a row stands for, apart from how it looks and whether it is checked: used to keep the keyboard on the same
/// row when the list is rebuilt.
enum GearItemKey: Hashable {
    case subpanel(GearView)
    case speed(UInt64)
    case audio(Int64)
    case subtitle(Int64?)
    case secondarySubtitle(Int64?)
    case showOriginal(Int64)
    case loadSubtitles
    case chapter(Int)
    case sleepSetting(SleepSetting)
    case sleepAction(SleepAction)
    case rotate(Int)
    case projection(String)
    case resetView
    case slideshowInterval(UInt32)
}

struct GearItem: Equatable {
    static let dividerHeight: CGFloat = 9

    var label: String
    var enabled: Bool
    var kind: GearItemKind

    static var divider: GearItem { GearItem(label: "", enabled: false, kind: .divider) }

    var isDivider: Bool { kind == .divider }
    var isInteractive: Bool { enabled && !isDivider }
    var height: CGFloat { isDivider ? Self.dividerHeight : Theme.gearRowH }

    var subpanelTarget: GearView? {
        if case .subpanel(let target, _, _) = kind { target } else { nil }
    }

    /// The choice a sub-page row shows on the right; `nil` when there is none to show.
    var valueText: String? {
        if case .subpanel(_, _, let value) = kind, !value.isEmpty { value } else { nil }
    }

    /// Whether a radio row is the choice; `nil` for rows that are not a choice.
    var checkedState: Bool? {
        if case .action(_, true, let checked) = kind { checked } else { nil }
    }

    var key: GearItemKey? {
        switch kind {
        case .subpanel(let target, _, _): return .subpanel(target)
        case .divider: return nil
        case .action(let action, _, _):
            switch action {
            case .speed(let speed): return .speed(speed.bitPattern)
            case .audio(let id): return .audio(id)
            case .subtitle(let id): return .subtitle(id)
            case .secondarySubtitle(let id): return .secondarySubtitle(id)
            case .showOriginalSubtitle(let id): return .showOriginal(id)
            case .loadSubtitles: return .loadSubtitles
            case .chapter(let index): return .chapter(index)
            case .sleepSetting(let setting): return .sleepSetting(setting)
            case .sleepAction(let action): return .sleepAction(action)
            case .rotate(let degrees): return .rotate(degrees)
            case .projection(let choice): return .projection(String(describing: choice))
            case .resetView: return .resetView
            case .slideshowInterval(let secs): return .slideshowInterval(secs)
            default: return nil
            }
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
}

enum GearRefresh: Equatable {
    case unchanged
    case updated
    case structureChanged
}

/// The state and layout of the gear panel, in panel coordinates (origin top left): the pages, the rows, the
/// keyboard stop, the scrolling and the hit test. Port of `GearPanel` in `windows/src/panels/gear/gear_panel.rs`;
/// the view only paints it.
struct GearPanelModel: PanelPointerModel {
    static let headerTop: CGFloat = 4
    static let headerGap: CGFloat = 4
    static let rowRadius: CGFloat = 10

    private(set) var view = GearView.root
    private(set) var title: String?
    private(set) var items: [GearItem] = []
    /// The load of the file the panel was opened for; the panel is stale once another file is loaded.
    let loadID: Int?
    private var offsets: [CGFloat] = [0]
    private(set) var maxHeight: CGFloat
    private(set) var scroll: CGFloat = 0
    var hot: GearPart?
    var pressed: GearPart?
    private(set) var focus = GearStop.item(0)
    var focusVisible: Bool

    init(state: MenuState, maxHeight: CGFloat, focusVisible: Bool) {
        self.maxHeight = max(maxHeight, 0)
        self.focusVisible = focusVisible
        loadID = state.loadID
        let built = Self.build(.root, state)
        title = built.title
        setItems(built.items)
        focus = defaultFocus(child: nil)
        scrollToFocus()
    }

    /// Whether the open file changed or closed since the panel was opened.
    func isStale(current: Int?) -> Bool { loadID != current }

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
        view == .root ? nil : CGRect(x: Theme.gearPad, y: Self.headerTop, width: Theme.gearW - 2 * Theme.gearPad, height: Theme.gearRowH)
    }

    func itemRect(_ index: Int) -> CGRect {
        CGRect(
            x: Theme.gearPad, y: viewTop + offsets[index] - scroll, width: Theme.gearW - 2 * Theme.gearPad,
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

    private mutating func setItems(_ new: [GearItem]) {
        offsets = [0]
        var total: CGFloat = 0
        for item in new {
            total += item.height
            offsets.append(total)
        }
        items = new
    }

    /// The title and rows of a page for the current state. The Audio row shows from two tracks, the Chapters row
    /// when the file has chapters.
    static func build(_ view: GearView, _ s: MenuState) -> (title: String?, items: [GearItem]) {
        let subtitles = s.capabilities.subtitles
        switch view {
        case .root:
            // The root of a picture is its own panel; the bar tells which one the file has.
            switch s.profile.bar {
            case .picture: return (nil, pictureRoot(s))
            // A model has no gear panel (`gear` is off in its profile).
            case .model: return (nil, [])
            case .timeline, .compact: break
            }
            var rows = [
                GearItem(
                    label: Strings.speedMenu, enabled: s.hasMedia && s.profile.speed,
                    kind: .subpanel(target: .speed, icon: .speed, value: MenuModel.speedLabel(s.speed))),
                GearItem(
                    label: Strings.subtitlesMenu, enabled: subtitles,
                    kind: .subpanel(target: .subtitles, icon: .closedCaption, value: subtitleSummary(s))),
            ]
            if s.audio.count > 1 {
                rows.append(GearItem(
                    label: Strings.audioTracks, enabled: true,
                    kind: .subpanel(target: .audio, icon: .graphicEq, value: audioSummary(s))))
            }
            if !s.chapters.isEmpty, s.loadID != nil {
                rows.append(GearItem(
                    label: Strings.text(.accChapters), enabled: !s.cast.casting,
                    kind: .subpanel(target: .chapters, icon: .formatListBulleted, value: chapterSummary(s))))
            }
            rows.append(GearItem(
                label: Strings.text(.menuSleepTimer), enabled: true,
                kind: .subpanel(target: .sleep, icon: .bedtime, value: sleepSummary(s.sleep))))
            return (nil, rows)
        case .speed:
            return (Strings.speedMenu, rows(of: MenuModel.speed(s)))
        case .subtitles:
            var rows = rows(of: MenuModel.subtitleTracks(s))
            rows.append(.divider)
            rows.append(GearItem(
                label: Strings.loadSubtitles, enabled: subtitles, kind: .action(action: .loadSubtitles, radio: false, checked: false)))
            rows.append(GearItem(
                label: Strings.text(.secondSubtitle), enabled: MenuModel.hasSecondarySubtitles(s),
                kind: .subpanel(target: .secondarySubtitles, icon: nil, value: secondarySummary(s))))
            return (Strings.subtitlesMenu, rows)
        case .secondarySubtitles:
            return (Strings.text(.secondSubtitle), rows(of: MenuModel.secondaryTracks(s)))
        case .audio:
            return (Strings.audioTracks, rows(of: MenuModel.audioTracks(s)))
        case .chapters:
            return (Strings.text(.accChapters), rows(of: MenuModel.chapters(s)))
        case .rotate:
            return (Strings.text(.menuRotate), rows(of: MenuModel.rotations(s)))
        case .view360:
            return (Strings.menu360, rows(of: MenuModel.projection(s, forGear: true)))
        case .slideshowInterval:
            return (Strings.text(.settingSlideshowInterval), rows(of: MenuModel.slideshowInterval(s)))
        case .sleep:
            return (Strings.text(.menuSleepTimer), rows(of: MenuModel.sleep(s)))
        }
    }

    /// The rows of the root page for a picture: its rotation, its 360 mode (when it can have one) and the slideshow
    /// interval. A picture has no speed, subtitles, audio or chapters.
    private static func pictureRoot(_ s: MenuState) -> [GearItem] {
        let caps = s.capabilities
        var rows = [
            GearItem(
                label: Strings.text(.menuRotate), enabled: caps.rotate,
                kind: .subpanel(target: .rotate, icon: .rotateRight, value: "\(s.rotation)°")),
        ]
        if s.profile.view360 {
            rows.append(GearItem(
                label: Strings.menu360, enabled: caps.view360,
                kind: .subpanel(target: .view360, icon: .view360, value: projectionSummary(s))))
        }
        rows.append(GearItem(
            label: Strings.text(.settingSlideshowInterval), enabled: true,
            kind: .subpanel(target: .slideshowInterval, icon: .timer, value: Strings.seekStep(s.slideshowIntervalSecs))))
        return rows
    }

    private static func projectionSummary(_ s: MenuState) -> String {
        switch s.projection {
        case nil: Strings.projectionAuto
        case .equirectangular?: Strings.projectionOn
        case .equirectangular180?: Strings.projectionOn180
        case .flat?: Strings.projectionOff
        }
    }

    /// Choice rows of a menu model list: separators become dividers, submenus are left out.
    private static func rows(of entries: [MenuEntry]) -> [GearItem] {
        entries.compactMap { entry in
            switch entry {
            case .separator: return .divider
            case .submenu: return nil
            case .item(let action, let title, let checked, let enabled, _):
                return GearItem(label: title, enabled: enabled, kind: .action(action: action, radio: action != .loadSubtitles, checked: checked))
            }
        }
    }

    /// What the Sleep timer row shows: off, the minutes left, or what it waits for.
    private static func sleepSummary(_ sleep: SleepMenuState) -> String {
        switch sleep.setting {
        case .minutes(let minutes): Strings.format(.sleepMinutes, ["minutes": "\(sleep.minutesLeft ?? minutes)"])
        default: SeriesRules.sleepChoiceText(sleep.setting)
        }
    }

    private static func subtitleSummary(_ s: MenuState) -> String {
        (s.subtitleCurrent ?? s.secondary.current).flatMap { id in s.subtitles.first { $0.id == id }?.label } ?? Strings.subtitlesNone
    }

    private static func secondarySummary(_ s: MenuState) -> String {
        s.secondary.current.flatMap { id in s.subtitles.first { $0.id == id }?.label } ?? Strings.subtitlesNone
    }

    private static func audioSummary(_ s: MenuState) -> String {
        s.audioCurrent.flatMap { id in s.audio.first { $0.id == id }?.label } ?? ""
    }

    private static func chapterSummary(_ s: MenuState) -> String {
        guard let current = s.chapterCurrent, s.chapters.indices.contains(current) else { return "" }
        return ChapterText.osdText(index: current, title: s.chapters[current].title)
    }

    // MARK: Refresh

    /// Takes the new state: the rows are rebuilt, the keyboard stays on the same row when it still exists, and a page
    /// that no longer applies gives way to its parent.
    mutating func refresh(_ state: MenuState) -> GearRefresh {
        if view == .audio, state.audio.count <= 1 {
            switchView(.root, state, focusChild: .audio)
            return .structureChanged
        }
        if view == .rotate, !state.capabilities.rotate {
            switchView(.root, state, focusChild: .rotate)
            return .structureChanged
        }
        if view == .view360, !state.capabilities.view360 {
            switchView(.root, state, focusChild: .view360)
            return .structureChanged
        }
        if view == .chapters, state.chapters.isEmpty || state.loadID == nil {
            switchView(.root, state, focusChild: nil)
            return .structureChanged
        }
        if view == .secondarySubtitles, !MenuModel.hasSecondarySubtitles(state) {
            switchView(.subtitles, state, focusChild: .secondarySubtitles)
            return .structureChanged
        }
        let built = Self.build(view, state)
        if built.title == title, built.items == items { return .unchanged }
        let structureChanged = items.count != built.items.count || zip(items, built.items).contains { $0.key != $1.key }
        let previousFocus = focus
        let focusedKey: GearItemKey? = if case .item(let i) = focus, items.indices.contains(i) { items[i].key } else { nil }
        let old = items
        let sameTarget = { (part: GearPart) -> Bool in
            switch part {
            case .back: return true
            case .item(let i):
                guard old.indices.contains(i), built.items.indices.contains(i) else { return false }
                return built.items[i].isInteractive && old[i].key == built.items[i].key && old[i].label == built.items[i].label
            }
        }
        hot = hot.flatMap { sameTarget($0) ? $0 : nil }
        pressed = pressed.flatMap { sameTarget($0) ? $0 : nil }
        title = built.title
        setItems(built.items)
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
        if let focusedKey {
            focus = items.firstIndex { $0.key == focusedKey && $0.isInteractive }.map(GearStop.item) ?? defaultFocus(child: nil)
        }
        if focusVisible, structureChanged || focus != previousFocus { scrollToFocus() }
        return structureChanged ? .structureChanged : .updated
    }

    // MARK: Pages

    mutating func switchView(_ new: GearView, _ state: MenuState, focusChild: GearView?) {
        let built = Self.build(new, state)
        view = new
        title = built.title
        setItems(built.items)
        scroll = 0
        hot = nil
        pressed = nil
        focus = defaultFocus(child: focusChild)
        scrollToFocus()
    }

    mutating func openSubpanel(_ target: GearView, _ state: MenuState) {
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
    private func defaultFocus(child: GearView?) -> GearStop {
        if let child, let i = items.firstIndex(where: { $0.isInteractive && $0.subpanelTarget == child }) { return .item(i) }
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
            case .subpanel(let target, _, _):
                openSubpanel(target, state)
                return .navigated
            case .action(let action, _, _): return .pick(action)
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
