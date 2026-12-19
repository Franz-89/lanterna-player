import Foundation

/// A bundled library as listed in `Contents/Resources/Licenses/README.txt`.
struct AboutComponent: Equatable {
    var name: String
    var version: String
    var licence: String

    /// The second line of a list entry: version and licence.
    var detail: String {
        switch (version.isEmpty, licence.isEmpty) {
        case (false, false): "\(version) \u{b7} \(licence)"
        case (false, true): version
        case (true, false): licence
        case (true, true): ""
        }
    }

    /// Everything on one line, for assistive technology.
    var spoken: String {
        let text = detail.replacingOccurrences(of: " \u{b7} ", with: ", ")
        return text.isEmpty ? name : "\(name), \(text)"
    }
}

/// Reads the component lines of the licence README: `name version (licence)  source-url`. Lines without a URL
/// (the introduction, the notes) are ignored. Port of `parse_components` in `windows/src/panels/about/about_panel.rs`.
enum AboutComponents {
    static func parse(_ readme: String) -> [AboutComponent] {
        readme.split(whereSeparator: \.isNewline).compactMap { parseLine(String($0)) }
    }

    private static func parseLine(_ raw: String) -> AboutComponent? {
        let line = raw.trimmingCharacters(in: .whitespaces)
        guard let urlAt = line.range(of: "http://") ?? line.range(of: "https://") else { return nil }
        var head = String(line[..<urlAt.lowerBound])
        while head.last?.isWhitespace == true { head.removeLast() }
        guard let open = head.range(of: " ("), let close = head.range(of: ")", options: .backwards),
            close.lowerBound > open.lowerBound
        else { return nil }
        let before = head[..<open.lowerBound].trimmingCharacters(in: .whitespaces)
        let inside = String(head[open.upperBound..<close.lowerBound])
        var name = before
        var version = ""
        if let space = before.lastIndex(where: \.isWhitespace) {
            name = before[..<space].trimmingCharacters(in: .whitespaces)
            version = before[before.index(after: space)...].trimmingCharacters(in: .whitespaces)
        }
        guard !name.isEmpty else { return nil }
        // A commit id is too long to read: keep its start.
        if version.count >= 20, version.allSatisfy(\.isHexDigit) { version = String(version.prefix(7)) }
        // "LGPL-2.1-or-later, built with -Dgpl=false" is long: the first licence says enough.
        let licence = inside.split(whereSeparator: { ",;".contains($0) }).first.map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
        return AboutComponent(name: name, version: version, licence: licence)
    }
}

/// What the About panel shows from the app bundle: the libraries and which buttons make sense.
struct AboutContent: Equatable {
    var components: [AboutComponent] = []
    /// The licences folder exists: its button is offered.
    var hasLicences = false
    /// The third-party notices file exists: its button is offered.
    var hasNotices = false

    static let folderName = "Licenses"
    static let readmeName = "README.txt"
    static let noticesName = "THIRD-PARTY-NOTICES.txt"

    /// Reads `<resources>/Licenses`. Without it (a development build) everything is empty and the panel says so.
    static func load(resources: URL?, fileManager: FileManager = .default) -> AboutContent {
        guard let resources else { return AboutContent() }
        let folder = resources.appendingPathComponent(folderName, isDirectory: true)
        var isFolder: ObjCBool = false
        guard fileManager.fileExists(atPath: folder.path, isDirectory: &isFolder), isFolder.boolValue else { return AboutContent() }
        let readme = fileManager.contents(atPath: folder.appendingPathComponent(readmeName).path)
            .map { String(decoding: $0, as: UTF8.self) } ?? ""
        return AboutContent(
            components: AboutComponents.parse(readme), hasLicences: true,
            hasNotices: fileManager.fileExists(atPath: folder.appendingPathComponent(noticesName).path))
    }
}

/// A clickable part of the panel.
enum AboutPart: Equatable {
    case close, licences, notices
}

/// What the panel asks the application to do.
enum AboutOutcome: Equatable {
    case none, close, openLicences, openNotices
}

/// Scrolling keys of the panel besides the arrows.
enum AboutScroll: Equatable {
    case line(Int), page(Int), home, end
}

/// The state and layout of the About panel, in panel coordinates (origin top left). Port of `AboutPanel` in
/// `windows/src/panels/about/about_panel.rs`; the view only paints it.
struct AboutPanelModel {
    var version: String
    var content: AboutContent
    var scroll: CGFloat = 0
    var height: CGFloat
    var hot: AboutPart?
    var pressed: AboutPart?
    var focus: AboutPart = .close
    var focusVisible = false

    static let itemH: CGFloat = 44
    static let line: CGFloat = 48
    static let buttonH: CGFloat = 40
    static let buttonGap: CGFloat = 8
    static let lanternK: CGFloat = 0.62
    private static let bottomGap: CGFloat = 8

    init(version: String, content: AboutContent, height: CGFloat) {
        self.version = version
        self.content = content
        self.height = height
        let stops = self.stops
        focus = stops[min(1, stops.count - 1)]
    }

    static var innerW: CGFloat { Theme.settingsW - 2 * Theme.settingsPad }

    static var closeRect: CGRect {
        CGRect(x: Theme.settingsW - Theme.settingsPad - 36, y: 18, width: 36, height: 36)
    }

    /// Panel-local positions of everything below the header, unscrolled.
    struct Layout {
        var licences: CGRect?
        var notices: CGRect?
        var separatorY: CGFloat
        var headingY: CGFloat
        var listY: CGFloat
    }

    var layout: Layout {
        var y: CGFloat = 250
        func button(_ present: Bool) -> CGRect? {
            guard present else { return nil }
            defer { y += Self.buttonH + Self.buttonGap }
            return CGRect(x: Theme.settingsPad, y: y, width: Self.innerW, height: Self.buttonH)
        }
        let licences = button(content.hasLicences)
        let notices = button(content.hasNotices)
        let separatorY = y + 6
        return Layout(licences: licences, notices: notices, separatorY: separatorY, headingY: separatorY + 14, listY: separatorY + 14 + 30)
    }

    /// The text lines of the list: one per component, or the fallback when there are none.
    var itemTexts: [String] {
        content.components.isEmpty ? [Strings.aboutNoLicences] : content.components.map(\.spoken)
    }

    var itemH: CGFloat { content.components.isEmpty ? 30 : Self.itemH }

    var contentHeight: CGFloat { layout.listY + CGFloat(itemTexts.count) * itemH + 16 }

    var maxScroll: CGFloat { max(contentHeight - height, 0) }

    /// The height of the area everything below the header scrolls in.
    var viewportHeight: CGFloat { max(height - Theme.settingsHeaderH - Self.bottomGap, 0) }

    mutating func setHeight(_ newHeight: CGFloat) {
        height = newHeight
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

    /// Rectangle of a part, scrolled (the close button is fixed).
    func rect(of part: AboutPart) -> CGRect? {
        let l = layout
        func shifted(_ r: CGRect?) -> CGRect? { r.map { $0.offsetBy(dx: 0, dy: -scroll) } }
        switch part {
        case .close: return Self.closeRect
        case .licences: return shifted(l.licences)
        case .notices: return shifted(l.notices)
        }
    }

    /// Rectangle of the version line (scrolled).
    var versionRect: CGRect { CGRect(x: Theme.settingsPad, y: 186 - scroll, width: Self.innerW, height: 22) }

    /// Rectangle of list entry `i` (scrolled).
    func itemRect(_ i: Int) -> CGRect {
        CGRect(x: Theme.settingsPad, y: layout.listY + CGFloat(i) * itemH - scroll, width: Self.innerW, height: itemH)
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    func isVisible(_ r: CGRect) -> Bool { r.maxY > Theme.settingsHeaderH && r.minY < height - Self.bottomGap }

    func parts() -> [(part: AboutPart, rect: CGRect)] {
        [AboutPart.close, .licences, .notices].compactMap { part in rect(of: part).map { (part, $0) } }
    }

    /// The part under a panel-local point; controls scrolled under the header are not clickable there.
    func hit(_ x: CGFloat, _ y: CGFloat) -> AboutPart? {
        let inRows = y >= Theme.settingsHeaderH && y < height - Self.bottomGap
        return parts().first { $0.rect.contains(CGPoint(x: x, y: y)) && ($0.part == .close || inRows) }?.part
    }

    var stops: [AboutPart] { parts().map(\.part) }

    private mutating func moveFocus(_ delta: Int) {
        let stops = stops
        let at = stops.firstIndex(of: focus) ?? 0
        focus = stops[((at + delta) % stops.count + stops.count) % stops.count]
        focusVisible = true
        scrollToFocus()
    }

    private mutating func scrollToFocus() {
        guard focus != .close, let r = rect(of: focus) else { return }
        let top = r.minY + scroll
        if top - scroll < Theme.settingsHeaderH {
            scroll = top - Theme.settingsHeaderH - 10
        } else if top + r.height - scroll > height - Self.bottomGap {
            scroll = top + r.height - height + Self.bottomGap
        }
        scroll = min(max(scroll, 0), maxScroll)
    }

    private static func activate(_ part: AboutPart) -> AboutOutcome {
        switch part {
        case .close: .close
        case .licences: .openLicences
        case .notices: .openNotices
        }
    }

    /// Activates a part with the pointer.
    mutating func click(_ part: AboutPart) -> AboutOutcome {
        focusVisible = false
        focus = part
        return Self.activate(part)
    }

    /// Handles a focus or activation key (the arrows scroll the list).
    mutating func key(_ key: SettingsKey) -> AboutOutcome {
        switch key {
        case .tab(let backwards): moveFocus(backwards ? -1 : 1)
        case .left: moveFocus(-1)
        case .right: moveFocus(1)
        case .up: scrollKey(.line(-1))
        case .down: scrollKey(.line(1))
        case .activate:
            focusVisible = true
            return Self.activate(focus)
        }
        return .none
    }
}
