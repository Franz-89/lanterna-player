import AppKit

/// Which font a width is asked for: the key caps or the descriptions.
enum ShortcutFace: Hashable {
    case cap, desc
}

/// Measures a text in points for a face; the view passes AppKit, the tests a fake.
typealias ShortcutMeasure = (String, ShortcutFace) -> CGFloat

/// What the panel asks the application to do.
enum ShortcutsOutcome: Equatable {
    case none, close
}

/// A clickable part of the panel.
enum ShortcutsPart: Equatable {
    case close
}

/// What assistive technology sees: a heading or a shortcut, with its place in the panel (scrolled).
struct ShortcutItem: Equatable {
    var name: String
    var isTitle: Bool
    var rect: CGRect
}

/// The state and layout of the keyboard shortcuts panel, in panel coordinates (origin top left). The topics
/// flow into as many columns as fit and the rest scrolls. Port of `ShortcutsPanel` in
/// `windows/src/panels/shortcuts/shortcuts_panel.rs`; the view only paints it.
struct ShortcutsPanelModel {
    // Points, the same numbers as the Windows panel.
    static let maxW: CGFloat = 1000
    static let colMinW: CGFloat = 290
    static let colGap: CGFloat = 24
    static let titleH: CGFloat = 30
    static let groupGap: CGFloat = 16
    static let entryH: CGFloat = 30
    static let chipH: CGFloat = 22
    static let chipPad: CGFloat = 7
    static let chipGap: CGFloat = 4
    static let slashW: CGFloat = 16
    static let lineH: CGFloat = 28
    static let descH: CGFloat = 24
    /// Least room between a description and the keys beside it.
    static let descGap: CGFloat = 14
    static let line: CGFloat = 48
    static let bottomPad: CGFloat = 16

    /// Where the parts of one entry sit, relative to the entry's rectangle.
    struct EntryLayout: Equatable {
        var chips: [(String, CGRect)]
        var slashes: [CGRect]
        var desc: CGRect
        var height: CGFloat

        static func == (a: EntryLayout, b: EntryLayout) -> Bool {
            a.slashes == b.slashes && a.desc == b.desc && a.height == b.height && a.chips.count == b.chips.count
                && zip(a.chips, b.chips).allSatisfy { $0.0 == $1.0 && $0.1 == $1.1 }
        }
    }

    /// One placed line of the panel: a topic title or an entry.
    struct Placed {
        var group: Int
        /// `nil` for the title of the group.
        var entry: Int?
        /// Panel-local, unscrolled.
        var rect: CGRect
        var parts: EntryLayout?
    }

    var groups: [ShortcutGroup]
    var width: CGFloat
    var height: CGFloat
    var scroll: CGFloat = 0
    var hot: ShortcutsPart?
    var pressed: ShortcutsPart?
    var focusVisible = false
    private(set) var placed: [Placed] = []
    private(set) var contentHeight: CGFloat = 0
    private(set) var columns = 1
    /// Widths measured once when the panel is built, so that a resize never needs a font.
    private var widths: [ShortcutFace: [String: CGFloat]] = [:]

    /// The panel width for a client area `client` wide: as wide as the content wants, within the window.
    static func width(forClient client: CGFloat) -> CGFloat {
        min(max(client - 2 * Theme.settingsInset, 0), maxW)
    }

    init(groups: [ShortcutGroup], width: CGFloat, height: CGFloat, measure: ShortcutMeasure) {
        self.groups = groups
        self.width = width
        self.height = height
        for entry in groups.flatMap(\.entries) {
            for cap in entry.alternatives.joined() where widths[.cap]?[cap] == nil {
                widths[.cap, default: [:]][cap] = measure(cap, .cap)
            }
            if widths[.desc]?[entry.description] == nil { widths[.desc, default: [:]][entry.description] = measure(entry.description, .desc) }
        }
        relayout()
    }

    private func measured(_ text: String, _ face: ShortcutFace) -> CGFloat { widths[face]?[text] ?? 0 }

    var innerW: CGFloat { max(width - 2 * Theme.settingsPad, 0) }

    var closeRect: CGRect { CGRect(x: width - Theme.settingsPad - 36, y: 18, width: 36, height: 36) }

    private func chipW(_ cap: String) -> CGFloat { max(measured(cap, .cap).rounded(.up) + 2 * Self.chipPad, Self.chipH) }

    /// The description on the left, the keys right-aligned to the column edge; when both do not fit on one
    /// line the keys move to their own lines below the description, still right-aligned.
    private func layoutEntry(_ e: ShortcutEntry, colW: CGFloat) -> EntryLayout {
        let widths: [[CGFloat]] = e.alternatives.map { $0.map(chipW) }
        func chordW(_ w: [CGFloat]) -> CGFloat { w.reduce(0, +) + Self.chipGap * CGFloat(max(w.count - 1, 0)) }
        let keysW = widths.map(chordW).reduce(0, +) + Self.slashW * CGFloat(max(widths.count - 1, 0))
        let descW = measured(e.description, .desc).rounded(.up)
        let beside = descW + Self.descGap + keysW <= colW
        // Chords per line: all of them beside the description, else as many as fit the column.
        var lines: [[Int]] = [[]]
        var used: CGFloat = 0
        for (i, w) in widths.enumerated() {
            let need = chordW(w) + (used > 0 ? Self.slashW : 0)
            if !beside && used > 0 && used + need > colW {
                lines.append([])
                used = 0
            }
            used += chordW(w) + (used > 0 ? Self.slashW : 0)
            lines[lines.count - 1].append(i)
        }
        let top: CGFloat = beside ? 0 : Self.descH
        let rowH: CGFloat = beside ? Self.entryH : Self.lineH
        var chips: [(String, CGRect)] = []
        var slashes: [CGRect] = []
        for (l, line) in lines.enumerated() {
            let lineW = line.map { chordW(widths[$0]) }.reduce(0, +) + Self.slashW * CGFloat(max(line.count - 1, 0))
            var x = colW - lineW
            let y = top + CGFloat(l) * rowH
            for (n, i) in line.enumerated() {
                if n > 0 {
                    slashes.append(CGRect(x: x, y: y, width: Self.slashW, height: rowH))
                    x += Self.slashW
                }
                for (j, cap) in e.alternatives[i].enumerated() {
                    if j > 0 { x += Self.chipGap }
                    let w = widths[i][j]
                    chips.append((cap, CGRect(x: x, y: y + (rowH - Self.chipH) / 2, width: w, height: Self.chipH)))
                    x += w
                }
            }
        }
        if beside {
            return EntryLayout(
                chips: chips, slashes: slashes,
                desc: CGRect(x: 0, y: 0, width: colW - keysW - Self.descGap, height: Self.entryH), height: Self.entryH)
        }
        return EntryLayout(
            chips: chips, slashes: slashes, desc: CGRect(x: 0, y: 0, width: colW, height: Self.descH),
            height: Self.descH + CGFloat(lines.count) * Self.lineH + 4)
    }

    private mutating func relayout() {
        let inner = innerW
        // A column is at least as wide as the longest description, so that no line is clipped.
        let longest = groups.flatMap(\.entries).map { measured($0.description, .desc).rounded(.up) }.max() ?? 0
        let colMin = max(Self.colMinW, longest + 2)
        let count = min(max(Int(((inner + Self.colGap) / (colMin + Self.colGap)).rounded(.down)), 1), max(groups.count, 1))
        let colW = max((inner - Self.colGap * CGFloat(count - 1)) / CGFloat(count), 0)
        let sizes = groups.map { $0.entries.map { layoutEntry($0, colW: colW) } }
        let heights = sizes.map { Self.titleH + $0.map(\.height).reduce(0, +) + Self.groupGap }
        var placed: [Placed] = []
        var content: CGFloat = 0
        let top = Theme.settingsHeaderH + 4
        for (col, range) in Self.partition(heights, columns: count).enumerated() {
            let x = Theme.settingsPad + CGFloat(col) * (colW + Self.colGap)
            var y = top
            for g in range {
                placed.append(Placed(group: g, entry: nil, rect: CGRect(x: x, y: y, width: colW, height: Self.titleH), parts: nil))
                y += Self.titleH
                for (e, parts) in sizes[g].enumerated() {
                    placed.append(Placed(group: g, entry: e, rect: CGRect(x: x, y: y, width: colW, height: parts.height), parts: parts))
                    y += parts.height
                }
                y += Self.groupGap
            }
            content = max(content, y)
        }
        self.placed = placed
        columns = count
        contentHeight = content + Self.bottomPad
        scroll = min(max(scroll, 0), maxScroll)
    }

    var maxScroll: CGFloat { max(contentHeight - height, 0) }

    /// The height of the area everything below the header scrolls in.
    var viewportHeight: CGFloat { max(height - Theme.settingsHeaderH - 8, 0) }

    mutating func setSize(width newWidth: CGFloat, height newHeight: CGFloat) {
        let changed = newWidth != width
        width = newWidth
        height = newHeight
        if changed { relayout() }
        scroll = min(max(scroll, 0), maxScroll)
    }

    mutating func scrollBy(_ delta: CGFloat) {
        scroll = min(max(scroll + delta, 0), maxScroll)
    }

    mutating func scrollKey(_ key: AboutScroll) {
        switch key {
        case .line(let d): scrollBy(CGFloat(d) * Self.line)
        case .page(let d): scrollBy(CGFloat(d) * max(viewportHeight - Self.line, Self.line))
        case .home: scroll = 0
        case .end: scroll = maxScroll
        }
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    func isVisible(_ r: CGRect) -> Bool { r.maxY > Theme.settingsHeaderH && r.minY < height - 8 }

    /// Titles and shortcuts in reading order (column by column), scrolled.
    var items: [ShortcutItem] {
        placed.map { p in
            let rect = p.rect.offsetBy(dx: 0, dy: -scroll)
            guard let e = p.entry else { return ShortcutItem(name: groups[p.group].title, isTitle: true, rect: rect) }
            return ShortcutItem(name: groups[p.group].entries[e].spoken, isTitle: false, rect: rect)
        }
    }

    /// The part under a panel-local point; the close button is fixed, the rest is not interactive.
    func hit(_ x: CGFloat, _ y: CGFloat) -> ShortcutsPart? { closeRect.contains(CGPoint(x: x, y: y)) ? .close : nil }

    func rect(of part: ShortcutsPart) -> CGRect { closeRect }

    /// Activates a part with the pointer.
    mutating func click(_ part: ShortcutsPart) -> ShortcutsOutcome {
        focusVisible = false
        return .close
    }

    /// Handles a focus or activation key (the arrows scroll; Tab only shows the ring on the one stop).
    mutating func key(_ key: SettingsKey) -> ShortcutsOutcome {
        switch key {
        case .tab, .left, .right: focusVisible = true
        case .up: scrollKey(.line(-1))
        case .down: scrollKey(.line(1))
        case .activate:
            // Only the focused Close button may be activated; without the ring the key does nothing.
            guard focusVisible else { return .none }
            return .close
        }
        return .none
    }

    /// Splits `heights` into at most `columns` runs of consecutive groups, as even as possible (the tallest
    /// column as short as it can be). Returns the group index ranges, one per column used.
    static func partition(_ heights: [CGFloat], columns: Int) -> [Range<Int>] {
        let total = heights.reduce(0, +)
        let tallest = heights.max() ?? 0
        var limit = max(tallest, total / CGFloat(columns))
        while true {
            var ranges: [Range<Int>] = []
            var start = 0
            var sum: CGFloat = 0
            for (i, h) in heights.enumerated() {
                if sum + h > limit + 0.01 && i > start {
                    ranges.append(start..<i)
                    start = i
                    sum = 0
                }
                sum += h
            }
            ranges.append(start..<heights.count)
            if ranges.count <= columns { return ranges }
            limit += 4
        }
    }
}
