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
    /// The "Ritardo: +300 ms" line: it only shows the value and is never run.
    case delayValue
    case resetSubtitleDelay
    case resetAudioDelay
    case subtitleSize(SubtitleSize)
    case toggleSubtitleBackground
    case repeatMode(Repeat)
    case repeatAb
    case toggleShuffle
    case openPlaylist
    case toggleFillScreen
    /// Adds this many degrees to the file's own rotation.
    case rotate(Int)
    /// `nil` follows the system's default output.
    case outputDevice(String?)
    case toggleClearerDialogue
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
    /// Generate subtitles from the audio, or stop the run that does.
    case speechToggle
    /// The language of the speech to recognize; `nil` detects it.
    case spokenLanguage(String?)
    /// Translate the selected subtitles, or stop the translation that runs.
    case translateToggle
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
    /// Delays of the current file in seconds.
    var subtitleDelay = 0.0
    var audioDelay = 0.0
    var subtitleSize = SubtitleSize.normal
    var subtitleBackground = false
    var repeatMode = Repeat.off
    var abLoop = AbLoop.off
    /// The video has a length, so a stretch of it can loop.
    var canRepeatAb = false
    var playlistCount = 0
    var shuffled = false
    var fillScreen = false
    /// The rotation the user added to the current file.
    var rotation = 0
    var audioDevices: [AudioDevice] = []
    /// The saved output device; `nil` is the system default.
    var audioDevice: String?
    var clearerDialogue = false
    /// The recent files are kept (the setting).
    var rememberRecent = true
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
    /// Generated and translated subtitles: the runs, the spoken language and what can be started.
    var speech = SpeechMenuState(
        run: .idle, language: nil, canGenerate: false, translateRun: .idle, translateTarget: "", translate: .noSubtitle)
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

    /// The audio tracks only (the Audio menu of the menu bar lists the other options itself).
    static func audioTracks(_ s: MenuState) -> [MenuEntry] {
        guard !s.audio.isEmpty else {
            // The action is never run: the entry is disabled.
            return [choice(.audio(0), Strings.noTracks, checked: false, enabled: false)]
        }
        return s.audio.map { choice(.audio($0.id), $0.label, checked: s.audioCurrent == $0.id) }
    }

    /// The delay value, its reset, the output device and the clearer dialogue: after the tracks in the Audio menu.
    static func audioOptions(_ s: MenuState) -> [MenuEntry] {
        delay(s.audioDelay, audio: true, enabled: s.hasMedia && !s.audio.isEmpty)
            + [
                .submenu(title: Strings.text(.menuOutputDevice), enabled: true, items: outputDevices(s)),
                choice(.toggleClearerDialogue, Strings.text(.clearerDialogue), checked: s.clearerDialogue, enabled: true),
            ]
    }

    static func audio(_ s: MenuState) -> [MenuEntry] {
        audioTracks(s) + [.separator] + audioOptions(s)
    }

    private static func delay(_ seconds: Double, audio: Bool, enabled: Bool) -> [MenuEntry] {
        [
            choice(.delayValue, DelayFormat.menuLabel(seconds), checked: false, enabled: false),
            choice(audio ? .resetAudioDelay : .resetSubtitleDelay, Strings.text(.resetDelay), checked: false,
                   enabled: enabled && DelayFormat.millis(seconds) != 0),
        ]
    }

    /// "System default", then every device mpv lists (its own "auto" entry is the first choice already).
    static func outputDevices(_ s: MenuState) -> [MenuEntry] {
        var entries = [choice(.outputDevice(nil), Strings.text(.windowsDefault), checked: s.audioDevice == nil)]
        for device in s.audioDevices where device.name != "auto" {
            entries.append(choice(.outputDevice(device.name), device.description, checked: s.audioDevice == device.name))
        }
        return entries
    }

    static func subtitles(_ s: MenuState) -> [MenuEntry] {
        let video = s.hasMedia && !s.isAudioFile
        var entries = [choice(.subtitle(nil), Strings.subtitlesNone, checked: s.hasMedia && s.subtitleCurrent == nil, enabled: video)]
        entries += s.subtitles.map { choice(.subtitle($0.id), $0.label, checked: s.subtitleCurrent == $0.id) }
        entries.append(.separator)
        entries.append(choice(.loadSubtitles, Strings.loadSubtitles, checked: false, enabled: video))
        entries += delay(s.subtitleDelay, audio: false, enabled: video)
        entries.append(.submenu(title: Strings.text(.subtitleSize), enabled: true, items: SubtitleSizes.all.map {
            choice(.subtitleSize($0.size), Strings.text($0.key), checked: s.subtitleSize == $0.size)
        }))
        entries.append(choice(.toggleSubtitleBackground, Strings.text(.subtitleBackground), checked: s.subtitleBackground, enabled: true))
        if s.subStyle.shown {
            entries.append(s.subStyle.noEncoder
                ? choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyleNoEncoder), checked: false, enabled: false)
                : choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyle), checked: s.subStyle.on, enabled: true))
        }
        entries += speechEntries(s, video: video)
        return entries
    }

    /// The entry that generates (or stops generating) subtitles, the language of the speech, and the entry that
    /// translates the selected subtitles. The same words and order as the Windows menu.
    static func speechEntries(_ s: MenuState, video: Bool) -> [MenuEntry] {
        let speech = s.speech
        let generate: (String, Bool)
        switch speech.run {
        case .idle: generate = (Strings.text(.menuSpeechGenerate), speech.canGenerate && video)
        case .downloading(let percent): generate = (Strings.format(.menuSpeechCancelDownload, ["percent": "\(percent)"]), true)
        case .generating(let percent): generate = (Strings.format(.menuSpeechStop, ["percent": "\(percent)"]), true)
        }
        var languages = [choice(.spokenLanguage(nil), Strings.text(.speechLanguageAuto), checked: speech.language == nil)]
        languages += SettingsRows.languages.map {
            choice(.spokenLanguage($0.code), $0.name, checked: speech.language == $0.code)
        }
        let name = Strings.languageName(speech.translateTarget) ?? speech.translateTarget.uppercased()
        let translate: (String, Bool)
        switch speech.translateRun {
        case .downloading(let percent): translate = (Strings.format(.menuSpeechCancelDownload, ["percent": "\(percent)"]), true)
        case .translating(let percent): translate = (Strings.format(.menuTranslateStop, ["percent": "\(percent)"]), true)
        case .idle:
            switch speech.translate {
            case .ready: translate = (Strings.format(.menuTranslate, ["language": name]), video)
            case .sameLanguage: translate = (Strings.format(.menuTranslateSame, ["language": name]), false)
            case .pictures: translate = (Strings.format(.menuTranslatePictures, ["language": name]), false)
            case .noSubtitle: translate = (Strings.format(.menuTranslate, ["language": name]), false)
            }
        }
        return [
            choice(.speechToggle, generate.0, checked: speech.run != .idle, enabled: generate.1),
            .submenu(title: Strings.text(.menuSpeechLanguage), enabled: true, items: languages),
            choice(.translateToggle, translate.0, checked: speech.translateRun != .idle, enabled: translate.1),
        ]
    }

    static func repeatModes(_ s: MenuState) -> [MenuEntry] {
        RepeatModes.all.map { choice(.repeatMode($0.mode), Strings.text($0.key), checked: s.repeatMode == $0.mode, enabled: s.hasMedia) }
    }

    /// Playback: the A-B repeat, shuffle and the playlist, after the speed and repeat submenus.
    static func playbackExtras(_ s: MenuState) -> [MenuEntry] {
        [
            choice(.repeatAb, Strings.text(s.abLoop.menuKey), checked: s.abLoop != .off, enabled: s.canRepeatAb, key: MenuKey.of(.repeatAb)),
            choice(.toggleShuffle, Strings.text(.menuShuffle), checked: s.shuffled && s.playlistCount > 1,
                   enabled: s.hasMedia && s.playlistCount > 1),
            choice(.openPlaylist, Strings.text(.playlistTitle), checked: false,
                   enabled: s.hasMedia && s.playlistCount > 0 && !s.pip, key: MenuKey.of(.playlist)),
        ]
    }

    /// Video: the crop that fills the window, and the rotation. Neither applies to audio or 360 video.
    static func pictureOptions(_ s: MenuState) -> [MenuEntry] {
        let flat = s.hasMedia && !s.isAudioFile && !s.is360
        return [
            choice(.toggleFillScreen, Strings.text(.menuFillScreen), checked: s.fillScreen, enabled: flat, key: MenuKey.of(.fillScreen)),
            .submenu(title: Strings.text(.menuRotate), enabled: flat, items: rotations(s)),
        ]
    }

    static func rotations(_ s: MenuState) -> [MenuEntry] {
        let flat = s.hasMedia && !s.isAudioFile && !s.is360
        return VideoRotations.all.map { choice(.rotate($0), "\($0)°", checked: s.rotation == $0, enabled: flat) }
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

        /// File > Apri recenti: the list, then "Cancella menu". Nothing is listed while the setting is off.
    static func recents(_ s: MenuState) -> [MenuEntry] {
        let files = s.rememberRecent ? s.recents : []
        var entries = files.map { choice(.openRecent($0.url), $0.title, checked: false) }
        if !entries.isEmpty { entries.append(.separator) }
        entries.append(choice(.clearRecents, Strings.clearRecents, checked: false, enabled: !files.isEmpty))
        return entries
    }

    /// The right-click menu, in the order of the Windows one: Playback holds the
    /// speed, Video the aspect ratio, the 360 view and the screenshot.
    static func contextMenu(_ s: MenuState) -> [MenuEntry] {
        let video = s.hasMedia && !s.isAudioFile
        return [
            .submenu(title: Strings.audioTracks, enabled: true, items: audio(s)),
            .submenu(title: Strings.subtitlesMenu, enabled: true, items: subtitles(s)),
            .submenu(title: Strings.playbackMenu, enabled: s.hasMedia, items: [
                .submenu(title: Strings.speedMenu, enabled: s.hasMedia, items: speed(s)),
                .submenu(title: Strings.text(.menuRepeat), enabled: s.hasMedia, items: repeatModes(s)),
            ] + playbackExtras(s)),
            .submenu(title: Strings.videoMenu, enabled: video, items: [
                .submenu(title: Strings.aspectMenu, enabled: video, items: aspect(s)),
            ] + pictureOptions(s) + [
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
            .submenu(title: Strings.openRecent, enabled: s.rememberRecent && !s.recents.isEmpty, items: recents(s)),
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
    /// Asks the store to read its list again; the next time the menu opens shows the result.
    func refresh()
}

extension RecentStore {
    func refresh() {}
}

/// The recent files of the core's list (`RecentTracker`): the ones the start screen and the menu share. The Dock
/// and Finder lists of the system are cleared with it.
struct HistoryRecentStore: RecentStore {
    let tracker: RecentTracker
    var urls: [URL] { RecentRules.menuFiles(tracker.entries).map { URL(fileURLWithPath: $0.path) } }
    /// The tracker records the file itself, with its position.
    func note(_ url: URL) {}
    func clear() {
        tracker.clear()
        SystemRecentStore().clear()
    }
    func refresh() { tracker.refresh() }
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
