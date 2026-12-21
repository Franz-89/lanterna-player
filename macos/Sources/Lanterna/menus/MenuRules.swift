import Foundation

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
    /// Video > "Riempi lo schermo" (Z) and the "Ruota" submenu.
    case fillScreen, rotateMenu
    case fullscreen, screenshot, pictureInPicture
    /// The "Video a 360°" submenu, its four modes, and "Ripristina vista".
    case projectionMenu, projectionMode, resetView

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
    /// An audio file is open: the features that need a picture are off.
    var audio = false
    /// The video has a length, so a stretch of it can loop.
    var canRepeatAb = false
    /// Files in the playlist.
    var playlistCount = 0
    /// The audio goes to a receiver, which has the volume.
    var passthrough = false
    var muted = false
    /// The open file is a network address.
    var address = false
}

enum MenuRules {
    static func isEnabled(_ command: MenuCommand, _ c: MenuContext) -> Bool {
        if command.usesBareKey && !c.playerWindowIsKey { return false }
        switch command {
        case .alwaysOnTop, .phoneRemote: return !c.pip
        case .statistics: return c.hasMedia && !c.pip
        // The volume is the receiver's while the audio goes out as a bitstream.
        case .volumeUp, .volumeDown: return c.hasMedia && !c.passthrough
        // A mute that is on can be turned off whatever the audio output.
        case .mute: return c.hasMedia && (!c.passthrough || c.muted)
        // A TV cannot play an address the app does not serve: the entry would only fail.
        case .castMenu: return c.hasMedia && !c.address
        case .about, .open, .openAddress, .close, .fullscreen, .recentMenu, .settings, .shortcuts, .sleepMenu, .introMenu: return true
        case .playPause, .seekForward, .seekBack, .speedUp, .speedDown,
             .speedMenu, .repeatMenu, .cycleRepeat:
            return c.hasMedia
        // Subtitle files only go on a video (audio files show no subtitles).
        case .loadSubtitles: return c.hasMedia && !c.audio
        // Picture-in-Picture, the 360 view, the aspect ratio and the screenshot need a picture.
        case .screenshot, .pictureInPicture, .projectionMenu, .projectionMode, .aspectMenu:
            return c.hasMedia && !c.audio
        case .resetView: return c.hasMedia && !c.audio && c.is360
        // The crop and the rotation are for flat video: a 360 video has its own view.
        case .fillScreen, .rotateMenu: return c.hasMedia && !c.audio && !c.is360
        case .repeatAb: return c.hasMedia && c.canRepeatAb
        case .shuffle: return c.hasMedia && c.playlistCount > 1
        case .playlist: return c.hasMedia && c.playlistCount > 0 && !c.pip
        case .nextFile: return c.hasMedia && c.hasNextFile
        case .previousFile: return c.hasMedia && c.hasPreviousFile
        case .nextChapter, .previousChapter: return c.hasMedia && c.chapterCount > 0
        case .speedReset: return c.hasMedia && abs(c.speed - 1) > 0.001
        case .audioTracks: return c.hasMedia && c.audioTrackCount > 0
        }
    }
}
