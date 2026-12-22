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
    /// Moves the primary subtitle delay by this many milliseconds.
    case subtitleDelay(Int)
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
    /// The log colour conversion: `off`, a format id of `logColorFormats()` or `lut:<path>`.
    case logColors(String)
    /// Asks for a `.cube` file for the log colour conversion.
    case loadLut
    /// `nil` follows the system's default output.
    case outputDevice(String?)
    case toggleClearerDialogue
    case speed(Double)
    /// Jump to the chapter with this index.
    case chapter(Int)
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
    /// Asks for a network address and plays it.
    case openAddress
    /// Opens the phone remote control panel (switching the remote on when it is off).
    case phoneRemote
    /// Shows or hides the playback statistics.
    case showStatistics
    case openSettings
    case openAbout
    /// A file of the recent list, or an address: the path as the list keeps it.
    case openRecent(String)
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
    /// The second subtitle track; `nil` turns it off.
    case secondarySubtitle(Int64?)
    /// Shows (or hides) the original of the translation as the second track.
    case showOriginalSubtitle(Int64)
    /// Moves the second track's delay by this many milliseconds; `nil` sets it back to 0.
    case secondaryDelay(Int?)
    /// The second track's position, in percent of the picture's height.
    case secondaryPosition(UInt8)
    /// Aligns the subtitle with the audio, or cancels the run that does.
    case subtitleSync
    /// Brings back the subtitle the synchronization replaced.
    case undoSubtitleSync
    /// Series intro: marks where the opening starts here, where it ends here, or forgets the mark of the series.
    case markIntroStart, markIntroEnd, forgetIntro
    /// The sleep timer: what it waits for.
    case sleepSetting(SleepSetting)
    /// What the sleep timer does when it ends.
    case sleepAction(SleepAction)
    case previousFile, nextFile, toggleSlideshow
    /// Plays the clip of a motion photo, or brings the picture back.
    case toggleMotion
    /// The seconds each picture shows in a slideshow.
    case slideshowInterval(UInt32)
    case imageFit, imageActualSize, imageZoomIn, imageZoomOut
    /// Shows or hides the information panel of the picture.
    case showImageInfo
}

/// The intro marking, for its submenu.
struct IntroMenuState: Equatable {
    /// The open file can be marked (a local video with a selected audio track, played here).
    var canMark = false
    /// Where the start was marked in this file, seconds.
    var startAt: Double?
    /// The series has a mark, or one is being made.
    var hasMark = false
}

/// The second subtitle as the menus show it.
struct SecondaryMenuState: Equatable {
    /// The track shown as the second one.
    var current: Int64?
    /// The original of the translation on screen, which can be shown next to it.
    var original: Int64?
    /// The second track's delay in seconds.
    var delay = 0.0
    /// The second track's position; `nil` is the default.
    var position: UInt8?
}

/// The "synchronize with audio" entry as the menus show it.
struct SyncMenuState: Equatable {
    /// The subtitle shown can be synchronized.
    var enabled = false
    /// The percentage of the run that is going.
    var progress: UInt8?
    /// A synchronized copy is in use: the original can come back.
    var undo = false
}

struct TrackItem: Equatable {
    var id: Int64
    var label: String
}

/// Everything the dynamic menus need to know about the player and the window.
struct MenuState {
    var hasMedia = false
    /// What the kind of the open file allows.
    var profile = defaultMediaProfile()
    var audio: [TrackItem] = []
    var audioCurrent: Int64?
    var subtitles: [TrackItem] = []
    var subtitleCurrent: Int64?
    /// The chapters of the file and the one the position is in.
    var chapters: [Chapter] = []
    var chapterCurrent: Int?
    /// Identifies the load of the open file (changes with every load); `nil` without media.
    var loadID: Int?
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
    /// The log colour conversion of the current file.
    var logColors = "off"
    var audioDevices: [AudioDevice] = []
    /// The saved output device; `nil` is the system default.
    var audioDevice: String?
    var clearerDialogue = false
    /// The audio goes to a receiver, which has the volume.
    var passthrough = false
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
    var secondary = SecondaryMenuState()
    var subtitleSync = SyncMenuState()
    /// The sleep timer: what it waits for, how long is left and what it does at the end.
    var sleep = SleepMenuState()
    /// The series intro marking.
    var intro = IntroMenuState()
    /// The phone remote control is on.
    var remoteOn = false
    /// Picture viewing: whether there is a file to step to either way, whether the slideshow runs or can start, its
    /// interval and the zoom of the picture.
    var hasPrevious = false
    var hasNext = false
    var slideshow = false
    var canSlideshow = false
    /// The flat picture has a clip to play, and the clip plays.
    var canMotion = false
    var motion = false
    var slideshowIntervalSecs: UInt32 = 5
    var imageView: ImageViewState?
    /// A file is being opened.
    var loading = false

    /// Which playback commands are available for this menu state.
    var capabilities: CommandCapabilities {
        commandCapabilities(context: CommandContext(
            hasMedia: hasMedia, profile: profile, is360: is360,
            loading: loading, pip: pip, playlistCount: UInt32(clamping: playlistCount)))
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

/// One line of a menu, as plain data: both the menu bar and the right-click menu are built from it, so
/// the two cannot drift apart, and the structure can be tested without AppKit.
indirect enum MenuEntry: Equatable {
    case item(action: MenuAction, title: String, checked: Bool, enabled: Bool, key: MenuKey?)
    case submenu(title: String, enabled: Bool, items: [MenuEntry])
    case separator

    /// The same line without the key shown on it.
    var withoutKey: MenuEntry {
        if case .item(let action, let title, let checked, let enabled, _) = self {
            return .item(action: action, title: title, checked: checked, enabled: enabled, key: nil)
        }
        return self
    }

    var title: String? {
        switch self {
        case .item(_, let title, _, _, _), .submenu(let title, _, _): title
        case .separator: nil
        }
    }
}
