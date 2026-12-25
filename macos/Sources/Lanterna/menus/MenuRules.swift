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
    /// File > "Convert…": the panel of the file conversion, listed where conversion is offered.
    case convert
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
    /// Video > "Edit picture": the photo editor.
    case editPicture
    /// Video > "3D models": back to the first view, the turntable and the wireframe.
    case modelResetView, modelAutoRotate, modelWireframe
    /// Video > 3D models > "Layers": the layers of the look the open file has.
    case modelLayersMenu
    /// Playback > "Play motion": the clip of a motion photo.
    case motion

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

enum MenuRules {
    /// Whether an item of the menu bar can be used: the rules are the core's (`menuAvailability`).
    /// `playerWindowIsKey`: an item with a bare key works only there, or it would swallow typing in another window.
    static func isEnabled(_ command: MenuCommand, _ facts: MenuFacts, speed: Double = 1, playerWindowIsKey: Bool = true) -> Bool {
        if command.usesBareKey && !playerWindowIsKey { return false }
        let can = menuAvailability(facts: facts)
        switch command {
        case .open, .openAddress, .close, .fullscreen, .recentMenu, .shortcuts: return true
        case .about, .settings: return can.panels
        case .alwaysOnTop: return can.alwaysOnTop
        case .phoneRemote: return can.phoneRemote
        // As the core has it in the context menu: with the panels, and not over a 3D model.
        case .convert: return can.panels && facts.profile.renderer != .model
        case .statistics: return can.statistics
        case .volumeUp, .volumeDown: return can.volume
        case .mute: return can.mute
        case .castMenu: return can.cast
        case .sleepMenu: return can.sleepTimer
        case .introMenu: return can.intro
        case .slideshow: return can.slideshow
        case .motion: return can.motion
        case .zoomMenu, .zoomFit, .zoomActual, .zoomIn, .zoomOut: return can.zoom
        case .imageInfo: return can.imageInfo
        case .editPicture: return can.edit
        case .modelResetView, .modelAutoRotate: return can.model
        case .modelWireframe: return can.modelWireframe
        case .modelLayersMenu: return can.modelLayers
        case .playPause: return can.playPause
        case .seekForward, .seekBack: return can.seek
        case .speedUp, .speedDown, .speedMenu: return can.speed
        case .speedReset: return can.speed && abs(speed - 1) > 0.001
        case .repeatMenu, .cycleRepeat: return can.`repeat`
        case .repeatAb: return can.repeatAb
        case .shuffle: return can.shuffle
        case .playlist: return can.playlist
        case .loadSubtitles: return can.subtitles
        case .screenshot: return can.screenshot
        case .pictureInPicture: return can.pip
        case .aspectMenu: return can.aspect
        case .projectionMenu, .projectionMode: return can.view360
        case .resetView: return can.resetView
        case .fillScreen: return can.fillScreen
        case .rotateMenu: return can.rotate
        case .logColorsMenu: return can.logColors
        case .nextFile: return can.nextFile
        case .previousFile: return can.previousFile
        case .chaptersMenu: return can.chapters
        case .nextChapter, .previousChapter: return can.chapterJump
        case .audioTracks: return can.audioTracks
        }
    }
}
