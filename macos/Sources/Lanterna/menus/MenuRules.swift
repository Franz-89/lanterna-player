import Foundation
import LanternaCore

/// The commands of the menu bar that depend on what is loaded.
enum MenuCommand: CaseIterable {
    case about, settings, open, close
    /// File > "Address…": plays a network address.
    case openAddress
    /// Video > "Statistics": the playback diagnostics panel.
    case statistics
    /// "Scorciatoie da tastiera" (F1): the panel that lists the keys.
    case shortcuts
    case playPause, seekForward, seekBack, nextFile, previousFile, nextChapter, previousChapter
    case speedUp, speedDown, speedReset
    case audioTracks, volumeUp, volumeDown, mute
    case loadSubtitles
    /// The "Velocità" and "Rapporto d'aspetto" submenus, "Sempre in primo piano" and File > "Apri recenti".
    case speedMenu, aspectMenu, alwaysOnTop, recentMenu
    /// The "Trasmetti alla TV" submenu: a TV needs a file to show.
    case castMenu
    /// Playback > "Ripetizione" (the submenu) and the key that cycles the modes.
    case repeatMenu, cycleRepeat
    /// Playback > the A-B repeat (B), "Casuale" and the playlist panel (⌘P).
    case repeatAb, shuffle, playlist
    /// Playback > "Sleep timer": it can be set before a file is open.
    case sleepMenu
    /// Playback > "Phone remote control…": it can be switched on before a file is open.
    case phoneRemote
    /// Playback > "Series intro": the marks are enabled one by one.
    case introMenu
    /// Playback > "Chapters": the list of the chapters of the file.
    case chaptersMenu
    /// Video > "Riempi lo schermo" (Z) and the "Ruota" submenu.
    case fillScreen, rotateMenu
    /// Video > "Log colors".
    case logColorsMenu
    case fullscreen, screenshot, pictureInPicture
    /// The "Video a 360°" submenu, its four modes, and "Ripristina vista".
    case projectionMenu, projectionMode, resetView
    /// Playback > "Slideshow", and Video > "Zoom" with its four entries (pictures).
    case slideshow, zoomMenu, zoomFit, zoomActual, zoomIn, zoomOut
    /// Video > "Information": the information panel of the picture.
    case imageInfo
    /// Playback > "Play motion": the clip of a motion photo.
    case motion
    /// Video > "3D models": back to the first view, the turntable and the wireframe.
    case modelResetView, modelAutoRotate, modelWireframe

    /// Commands whose menu key is a bare key (arrows, Space, brackets...). They would swallow typing in
    /// another window's field, so they only work while the player window is the key window.
    var usesBareKey: Bool {
        switch self {
        case .playPause, .seekForward, .seekBack, .nextChapter, .previousChapter, .speedUp, .speedDown, .speedReset,
             .volumeUp, .volumeDown, .resetView, .pictureInPicture, .shortcuts, .repeatAb, .fillScreen:
            true
        default:
            false
        }
    }
}

/// What the menu needs to know to enable or disable its items.
struct MenuContext: Equatable {
    var hasMedia = false
    var hasPreviousFile = false
    var hasNextFile = false
    var chapterCount = 0
    var audioTrackCount = 0
    var speed = 1.0
    /// Whether the current video is shown as a sphere.
    var is360 = false
    /// Whether the player window is the key window.
    var playerWindowIsKey = true
    /// Whether the window is the small Picture-in-Picture one.
    var pip = false
    /// What the kind of the open file allows.
    var profile = defaultMediaProfile()
    /// The video has a length, so a stretch of it can loop.
    var canRepeatAb = false
    /// Files in the playlist.
    var playlistCount = 0
    /// The audio goes to a receiver, which has the volume.
    var passthrough = false
    var muted = false
    /// The open file is a network address.
    var address = false
    /// The slideshow runs, or the folder has more than one file to show.
    var canSlideshow = false
    /// The flat picture has a clip to play.
    var canMotion = false
    /// A file is being opened: the entries that need a settled file are off until it loads.
    var loading = false
}

enum MenuRules {
    static func isEnabled(_ command: MenuCommand, _ c: MenuContext) -> Bool {
        if command.usesBareKey && !c.playerWindowIsKey { return false }
        let caps = commandCapabilities(context: CommandContext(
            hasMedia: c.hasMedia, profile: c.profile, is360: c.is360,
            loading: c.loading, pip: c.pip, playlistCount: UInt32(clamping: c.playlistCount)))
        switch command {
        case .alwaysOnTop, .phoneRemote: return !c.pip
        // The statistics are mpv's: a 3D model has none.
        case .statistics: return c.hasMedia && !c.pip && c.profile.renderer != .model
        case .modelResetView, .modelAutoRotate, .modelWireframe: return c.hasMedia && c.profile.renderer == .model
        // The volume is the receiver's while the audio goes out as a bitstream.
        case .volumeUp, .volumeDown: return c.hasMedia && c.profile.volume && !c.passthrough
        // A mute that is on can be turned off whatever the audio output.
        case .mute: return c.hasMedia && c.profile.volume && (!c.passthrough || c.muted)
        // A TV cannot play an address the app does not serve: the entry would only fail.
        case .castMenu: return c.hasMedia && !c.address
        case .about, .open, .openAddress, .close, .fullscreen, .recentMenu, .settings, .shortcuts: return true
        // A picture has no sleep timer or series to mark.
        case .sleepMenu: return !c.hasMedia || c.profile.sleepTimer
        case .introMenu: return !c.hasMedia || c.profile.introMenu
        case .slideshow: return c.hasMedia && c.canSlideshow
        case .motion: return c.hasMedia && c.canMotion
        case .zoomMenu, .zoomFit, .zoomActual, .zoomIn, .zoomOut: return c.hasMedia && c.profile.zoomPan && !c.is360
        case .imageInfo: return ImageInfoPanel.offered(hasMedia: c.hasMedia, profile: c.profile) && !c.pip
        case .playPause: return c.hasMedia && c.profile.playPause
        case .seekForward, .seekBack: return c.hasMedia && c.profile.timeline
        case .speedUp, .speedDown, .speedMenu: return c.hasMedia && c.profile.speed
        case .repeatMenu, .cycleRepeat: return c.hasMedia
        case .loadSubtitles: return caps.subtitles
        case .screenshot: return caps.screenshot
        case .pictureInPicture: return caps.pip
        case .aspectMenu: return caps.aspect
        case .projectionMenu, .projectionMode: return caps.view360
        case .resetView: return caps.view360 && c.is360
        case .fillScreen: return caps.fillScreen
        case .rotateMenu: return caps.rotate
        case .logColorsMenu: return caps.logColors
        case .repeatAb: return c.hasMedia && c.canRepeatAb
        case .shuffle: return caps.shuffle
        case .playlist: return caps.playlist
        case .nextFile: return c.hasMedia && c.hasNextFile
        case .previousFile: return c.hasMedia && c.hasPreviousFile
        case .nextChapter, .previousChapter, .chaptersMenu: return c.hasMedia && c.chapterCount > 0
        case .speedReset: return c.hasMedia && c.profile.speed && abs(c.speed - 1) > 0.001
        case .audioTracks: return c.hasMedia && c.audioTrackCount > 0
        }
    }
}
