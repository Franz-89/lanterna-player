import AppKit
import LanternaCore

/// Display aspect ratios the menus offer (the same five as Windows).
enum AspectChoice: CaseIterable, Equatable {
    case auto, wide16x9, standard4x3, cinema21x9, square

    /// Width / height to force, `nil` for the file's own.
    var ratio: Double? {
        switch self {
        case .auto: nil
        case .wide16x9: 16.0 / 9.0
        case .standard4x3: 4.0 / 3.0
        case .cinema21x9: 21.0 / 9.0
        case .square: 1
        }
    }

    var label: String {
        switch self {
        case .auto: Strings.aspectAuto
        case .wide16x9: "16:9"
        case .standard4x3: "4:3"
        case .cinema21x9: "21:9"
        case .square: "1:1"
        }
    }
}

/// What choosing a menu entry does.
enum MenuAction: Equatable {
    case audio(Int64)
    /// `nil` turns subtitles off.
    case subtitle(Int64?)
    case loadSubtitles
    case speed(Double)
    case aspect(AspectChoice)
    /// The 360 mode of the current file; `nil` follows the file's metadata.
    case projection(ProjectionOverride?)
    case resetView
    /// Level the horizon of Insta360 videos with the camera's motion data.
    case toggleLevelHorizon
    case screenshot
    case toggleTopmost
    case togglePip
    case openFile
    case openSettings
    case openAbout
    case openRecent(URL)
    case clearRecents
    /// Start casting to the TV with this id.
    case castTo(UInt64)
    case castStop
    case castSearch
    /// Keep the look of ASS subtitles while casting (they are printed into the video).
    case toggleKeepSubStyle
}

struct TrackItem: Equatable {
    var id: Int64
    var label: String
}

/// Everything the dynamic menus need to know about the player and the window.
struct MenuState {
    var hasMedia = false
    /// An audio file is open: no aspect ratio, 360 view or Picture-in-Picture.
    var isAudioFile = false
    var audio: [TrackItem] = []
    var audioCurrent: Int64?
    var subtitles: [TrackItem] = []
    var subtitleCurrent: Int64?
    var speed = 1.0
    var aspect = AspectChoice.auto
    /// The manual 360 choice for the current file (`nil`: automatic).
    var projection: ProjectionOverride?
    var is360 = false
    /// The setting that levels the horizon of Insta360 videos.
    var levelHorizon = true
    /// The current video carries the motion data that levels it.
    var canLevel = false
    var topmost = false
    var pip = false
    var settingsEnabled = false
    var aboutEnabled = false
    var recents: [RecentFile] = []
    /// The TVs found, and whether a cast or a search is running.
    var cast = CastMenuState()
    /// The "keep the subtitle style" entry of the Subtitles menu.
    var subStyle = SubStyleMenuState()
}

/// A key shown on a menu item, taken from the keyboard table (`KeyBindings`) so that the menu and the
/// shortcuts panel say the same thing. A bare key has no modifier (AppKit would default to ⌘).
struct MenuKey: Equatable {
    var key: String
    var modifiers: NSEvent.ModifierFlags

    init(_ chord: KeyChord) {
        key = chord.key.menuKey
        modifiers = chord.modifiers
    }

    /// The key of a menu command, `nil` when the table has none.
    static func of(_ command: MenuCommand) -> MenuKey? { KeyBindings.chord(of: command).map(MenuKey.init) }
}

/// One line of a menu, as plain data: both the menu bar and the right-click menu are built from it, so
/// the two cannot drift apart, and the structure can be tested without AppKit.
indirect enum MenuEntry: Equatable {
    case item(action: MenuAction, title: String, checked: Bool, enabled: Bool, key: MenuKey?)
    case submenu(title: String, enabled: Bool, items: [MenuEntry])
    case separator

    var title: String? {
        switch self {
        case .item(_, let title, _, _, _), .submenu(let title, _, _): title
        case .separator: nil
        }
    }
}

/// The menus' contents. Each function is one submenu; `contextMenu` is the right-click menu.
enum MenuModel {
    static let speeds: [Double] = [0.5, 0.75, 1, 1.25, 1.5, 2]

    private static func choice(_ action: MenuAction, _ title: String, checked: Bool, enabled: Bool = true, key: MenuKey? = nil) -> MenuEntry {
        .item(action: action, title: title, checked: checked, enabled: enabled, key: key)
    }

    static func audio(_ s: MenuState) -> [MenuEntry] {
        guard !s.audio.isEmpty else {
            // The action is never run: the entry is disabled.
            return [choice(.audio(0), Strings.noTracks, checked: false, enabled: false)]
        }
        return s.audio.map { choice(.audio($0.id), $0.label, checked: s.audioCurrent == $0.id) }
    }

    static func subtitles(_ s: MenuState) -> [MenuEntry] {
        var entries = [choice(.subtitle(nil), Strings.subtitlesNone, checked: s.hasMedia && s.subtitleCurrent == nil, enabled: s.hasMedia)]
        entries += s.subtitles.map { choice(.subtitle($0.id), $0.label, checked: s.subtitleCurrent == $0.id) }
        entries.append(.separator)
        entries.append(choice(.loadSubtitles, Strings.loadSubtitles, checked: false, enabled: s.hasMedia))
        if s.subStyle.shown {
            entries.append(s.subStyle.noEncoder
                ? choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyleNoEncoder), checked: false, enabled: false)
                : choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyle), checked: s.subStyle.on, enabled: true))
        }
        return entries
    }

    static func speed(_ s: MenuState) -> [MenuEntry] {
        speeds.map { choice(.speed($0), speedLabel($0), checked: abs(s.speed - $0) < 0.005) }
    }

    static func aspect(_ s: MenuState) -> [MenuEntry] {
        AspectChoice.allCases.map { choice(.aspect($0), $0.label, checked: s.aspect == $0) }
    }

    static func projection(_ s: MenuState) -> [MenuEntry] {
        let mono = StereoLayout.mono
        let modes: [(String, ProjectionOverride?)] = [
            (Strings.projectionAuto, nil),
            (Strings.projectionOn, .equirectangular(stereo: mono)),
            (Strings.projectionOn180, .equirectangular180(stereo: mono)),
            (Strings.projectionOff, .flat),
        ]
        var entries = modes.map { choice(.projection($0.1), $0.0, checked: s.projection == $0.1, enabled: s.hasMedia && !s.isAudioFile) }
        entries.append(.separator)
        entries.append(choice(.toggleLevelHorizon, Strings.levelHorizon, checked: s.levelHorizon, enabled: s.hasMedia && !s.isAudioFile && s.is360 && s.canLevel))
        entries.append(choice(.resetView, Strings.resetView, checked: false, enabled: s.hasMedia && !s.isAudioFile && s.is360, key: MenuKey.of(.resetView)))
        return entries
    }

    /// The cast list: the TVs (or the stop entry while casting), then the search.
    static func cast(_ c: CastMenuState) -> [MenuEntry] {
        var entries: [MenuEntry] = []
        if c.casting {
            entries.append(choice(.castStop, Strings.text(.menuCastStop), checked: false))
        } else if c.devices.isEmpty {
            entries.append(choice(.castSearch, Strings.text(.menuCastNone), checked: false, enabled: false))
        } else {
            entries += c.devices.map { choice(.castTo($0.id), CastModel.deviceTitle($0), checked: false) }
        }
        entries.append(.separator)
        entries.append(c.searching
            ? choice(.castSearch, Strings.text(.menuCastSearching), checked: false, enabled: false)
            : choice(.castSearch, Strings.text(.menuCastSearch), checked: false))
        return entries
    }

    /// File > Apri recenti: the list, then "Cancella menu".
    static func recents(_ s: MenuState) -> [MenuEntry] {
        var entries = s.recents.map { choice(.openRecent($0.url), $0.title, checked: false) }
        if !entries.isEmpty { entries.append(.separator) }
        entries.append(choice(.clearRecents, Strings.clearRecents, checked: false, enabled: !s.recents.isEmpty))
        return entries
    }

    /// The right-click menu, in the order of the Windows one: Playback holds the
    /// speed, Video the aspect ratio, the 360 view and the screenshot.
    static func contextMenu(_ s: MenuState) -> [MenuEntry] {
        let video = s.hasMedia && !s.isAudioFile
        return [
            .submenu(title: Strings.audioTracks, enabled: !s.audio.isEmpty, items: audio(s)),
            .submenu(title: Strings.subtitlesMenu, enabled: s.hasMedia, items: subtitles(s)),
            .submenu(title: Strings.playbackMenu, enabled: s.hasMedia, items: [
                .submenu(title: Strings.speedMenu, enabled: s.hasMedia, items: speed(s)),
            ]),
            .submenu(title: Strings.videoMenu, enabled: video, items: [
                .submenu(title: Strings.aspectMenu, enabled: video, items: aspect(s)),
                .submenu(title: Strings.menu360, enabled: video, items: projection(s)),
                .separator,
                choice(.screenshot, Strings.screenshot, checked: false, enabled: video, key: MenuKey.of(.screenshot)),
            ]),
            .separator,
            choice(.toggleTopmost, Strings.alwaysOnTop, checked: s.topmost || s.pip, enabled: !s.pip),
            choice(.togglePip, Strings.pictureInPicture, checked: s.pip, enabled: video, key: MenuKey.of(.pictureInPicture)),
            .submenu(title: Strings.text(.menuCast), enabled: s.hasMedia, items: cast(s.cast)),
            .separator,
            choice(.openFile, Strings.open, checked: false, key: MenuKey.of(.open)),
            choice(.openSettings, Strings.settings, checked: false, enabled: s.settingsEnabled, key: MenuKey.of(.settings)),
            choice(.openAbout, Strings.about, checked: false, enabled: s.aboutEnabled),
        ]
    }

    /// "Normale", "0,75×", "1,5×".
    static func speedLabel(_ v: Double) -> String {
        if abs(v - 1) < 1e-9 { return Strings.speedNormalLabel }
        return v.formatted(.number.precision(.fractionLength(0...2)).locale(Locale(identifier: "it_IT"))) + "×"
    }
}

/// A file of the recent list.
struct RecentFile: Equatable {
    var url: URL
    var title: String { url.lastPathComponent }
}

/// Where the recent files are kept. The system store makes them appear in the Dock and Finder menus too.
protocol RecentStore {
    var urls: [URL] { get }
    func note(_ url: URL)
    func clear()
}

struct SystemRecentStore: RecentStore {
    var urls: [URL] { NSDocumentController.shared.recentDocumentURLs }
    func note(_ url: URL) { NSDocumentController.shared.noteNewRecentDocumentURL(url) }
    func clear() { NSDocumentController.shared.clearRecentDocuments(nil) }
}

enum RecentFiles {
    static let limit = 10

    /// The entries of the menu: the store's order (newest first), without files that no longer exist.
    static func list(_ store: RecentStore, exists: (URL) -> Bool = { FileManager.default.fileExists(atPath: $0.path) }) -> [RecentFile] {
        var seen = Set<URL>()
        return store.urls.filter { exists($0) && seen.insert($0).inserted }.prefix(limit).map(RecentFile.init)
    }
}
