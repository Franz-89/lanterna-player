import AppKit
import LanternaCore

/// A key of a shortcut, as the keyboard shortcuts panel names it and as AppKit needs it for a menu item.
enum KeyName: Equatable, Sendable {
    case char(String)
    case left, right, up, down
    case space, returnKey, escape, delete, pageUp, pageDown, tab
    case function(Int)
    /// The Menu key of a PC keyboard (the key with a small menu drawn on it, next to the right Ctrl).
    case contextMenu

    /// The `keyCode` of the physical key (`KeyMap` matches keys by code for the special ones).
    var keyCode: UInt16? {
        switch self {
        case .left: KeyMap.left
        case .right: KeyMap.right
        case .up: KeyMap.up
        case .down: KeyMap.down
        case .returnKey: KeyMap.returnKey
        case .escape: KeyMap.escape
        case .space: KeyMap.space
        case .tab: 48
        case .contextMenu: KeyMap.contextMenu
        case .function(10): KeyMap.f10
        default: nil
        }
    }

    /// The `keyEquivalent` of a menu item.
    var menuKey: String {
        func scalar(_ key: Int) -> String { String(UnicodeScalar(UInt32(key)).map(Character.init) ?? " ") }
        switch self {
        case .char(let c): return c.lowercased()
        case .left: return scalar(NSLeftArrowFunctionKey)
        case .right: return scalar(NSRightArrowFunctionKey)
        case .up: return scalar(NSUpArrowFunctionKey)
        case .down: return scalar(NSDownArrowFunctionKey)
        case .space: return " "
        case .returnKey: return "\r"
        case .escape: return "\u{1B}"
        case .tab: return "\t"
        case .delete: return "\u{8}"
        case .pageUp: return scalar(NSPageUpFunctionKey)
        case .pageDown: return scalar(NSPageDownFunctionKey)
        case .function(let n): return scalar(NSF1FunctionKey + n - 1)
        // No menu item takes this key.
        case .contextMenu: return ""
        }
    }
}

/// A key with its modifiers: `⌘O`, `⇧←`, `F1`.
struct KeyChord: Equatable, Sendable {
    var modifiers: NSEvent.ModifierFlags = []
    var key: KeyName

    static func plain(_ key: KeyName) -> KeyChord { KeyChord(key: key) }
    static func char(_ c: String, _ modifiers: NSEvent.ModifierFlags = []) -> KeyChord { KeyChord(modifiers: modifiers, key: .char(c)) }

    /// The modifier symbols in the order the Mac writes them (⌃ ⌥ ⇧ ⌘), then the key.
    func caps(spoken: Bool) -> [String] {
        var out: [String] = []
        if modifiers.contains(.control) { out.append("⌃") }
        if modifiers.contains(.option) { out.append("⌥") }
        if modifiers.contains(.shift) { out.append("⇧") }
        if modifiers.contains(.command) { out.append("⌘") }
        out.append(name(spoken: spoken))
        return out
    }

    private func name(spoken: Bool) -> String {
        func arrow(_ symbol: String, _ word: Key) -> String { spoken ? Strings.text(word) : symbol }
        switch key {
        case .char(let c): return c.uppercased()
        case .left: return arrow("←", .keyLeft)
        case .right: return arrow("→", .keyRight)
        case .up: return arrow("↑", .keyUp)
        case .down: return arrow("↓", .keyDown)
        case .space: return Strings.text(.keySpace)
        case .returnKey: return spoken ? Strings.text(.keyEnter) : "↩"
        case .escape: return Strings.text(.keyEsc)
        case .tab: return Strings.text(.keyTab)
        case .delete: return spoken ? Strings.text(.keyBackspace) : "⌫"
        case .pageUp: return Strings.text(.keyPageUp)
        case .pageDown: return Strings.text(.keyPageDown)
        case .function(let n): return "F\(n)"
        case .contextMenu: return Strings.text(.keyMenu)
        }
    }
}

/// The heading a binding is listed under in the shortcuts panel.
enum KeyTopic: CaseIterable, Sendable {
    case playback, seeking, volume, subtitles, window, video, view360, images, models, general, focus

    /// Display order of the panel is the declaration order.
    var title: String {
        switch self {
        case .playback: Strings.text(.menuPlayback)
        case .seeking: Strings.text(.shortcutsSeeking)
        case .volume: Strings.text(.shortcutsVolume)
        case .subtitles: Strings.text(.menuSubtitles)
        case .window: Strings.text(.shortcutsWindow)
        case .video: Strings.text(.menuVideo)
        case .view360: Strings.text(.menu360)
        case .images: Strings.text(.imageFiles)
        case .models: Strings.text(.modelFiles)
        case .general: Strings.text(.shortcutsGeneral)
        case .focus: Strings.text(.shortcutsFocus)
        }
    }
}

/// One row of the keyboard table.
struct KeyBinding: Sendable {
    /// Who handles the key: `KeyMap` (keys of the player window), the menu bar (its key equivalent comes
    /// from this row), or the system (Quit, Hide).
    enum Handler: Sendable {
        case keyMap(KeyAction)
        case menu(MenuCommand)
        /// The keyboard focus over the bar (`ControlsController`).
        case barFocus
        case system
    }

    var chord: KeyChord
    var handler: Handler
    var topic: KeyTopic
    /// The mode the shortcut acts in: the same key can serve video and pictures.
    var scope: KeyScope
    /// What the shortcut does. Bindings of a topic with the same text share a line of the panel.
    var text: Key
}

/// The keyboard table: the single source of the shortcuts panel and of the key equivalents of the menu bar;
/// the keys `KeyMap` reads are checked against it by a test, so the panel cannot go stale.
enum KeyBindings {
    /// `scope` is only given when it differs from what the action or menu command says (the arrows are the picture's
    /// previous and next, though P and N work everywhere).
    private static func row(
        _ chord: KeyChord, _ handler: KeyBinding.Handler, _ topic: KeyTopic, _ text: Key, scope override: KeyScope? = nil
    ) -> KeyBinding {
        let scope: KeyScope
        switch handler {
        case .keyMap(let action): scope = action.scope
        case .menu(let command): scope = command.keyScope
        case .barFocus, .system: scope = .any
        }
        return KeyBinding(chord: chord, handler: handler, topic: topic, scope: override ?? scope, text: text)
    }

    static let all: [KeyBinding] = [
        // Playback
        row(.plain(.space), .menu(.playPause), .playback, .shortcutPlayPause),
        row(.char("k"), .keyMap(.togglePause), .playback, .shortcutPlayPause),
        row(.char("["), .menu(.speedDown), .playback, .shortcutSpeedDown),
        row(.char("<"), .keyMap(.speedStep(direction: -1)), .playback, .shortcutSpeedDown),
        row(.char("]"), .menu(.speedUp), .playback, .shortcutSpeedUp),
        row(.char(">"), .keyMap(.speedStep(direction: 1)), .playback, .shortcutSpeedUp),
        row(.plain(.delete), .menu(.speedReset), .playback, .shortcutSpeedReset),
        row(.char("r", .command), .menu(.cycleRepeat), .playback, .shortcutRepeat),
        row(.plain(.pageUp), .menu(.previousChapter), .playback, .shortcutPreviousChapter),
        row(.plain(.pageDown), .menu(.nextChapter), .playback, .shortcutNextChapter),
        row(.char("b"), .menu(.repeatAb), .playback, .shortcutRepeatAb),
        row(.char("b"), .keyMap(.repeatAb), .playback, .shortcutRepeatAb),
        row(.char("x"), .keyMap(.skipChapter), .playback, .shortcutSkip),
        row(KeyChord(modifiers: .shift, key: .char("x")), .keyMap(.markIntro), .playback, .shortcutMarkIntro),
        row(.char("t"), .keyMap(.cycleSleepTimer), .playback, .shortcutSleepTimer),
        row(.char("p", .command), .menu(.playlist), .playback, .shortcutPlaylist),
        row(.char("p"), .keyMap(.previousFile), .playback, .accPrevious),
        row(.char("n"), .keyMap(.nextFile), .playback, .accNext),
        // Seeking
        row(.plain(.left), .menu(.seekBack), .seeking, .shortcutSeekBack),
        row(.plain(.left), .keyMap(.seekStep(direction: -1)), .seeking, .shortcutSeekBack),
        row(.plain(.right), .menu(.seekForward), .seeking, .shortcutSeekForward),
        row(.plain(.right), .keyMap(.seekStep(direction: 1)), .seeking, .shortcutSeekForward),
        row(.char("j"), .keyMap(.seekSeconds(-10)), .seeking, .shortcutBack10),
        row(.char("l"), .keyMap(.seekSeconds(10)), .seeking, .shortcutForward10),
        row(KeyChord(modifiers: .shift, key: .left), .keyMap(.frameOrMinute(forward: false)), .seeking, .shortcutFrameBack),
        row(KeyChord(modifiers: .shift, key: .right), .keyMap(.frameOrMinute(forward: true)), .seeking, .shortcutFrameForward),
        row(.char(","), .keyMap(.frameStep(forward: false)), .seeking, .shortcutFrameStepBack),
        row(.char("."), .keyMap(.frameStep(forward: true)), .seeking, .shortcutFrameStepForward),
        row(.char("0"), .keyMap(.seekPercent(0)), .seeking, .shortcutSeekPercent),
        row(.char("1"), .keyMap(.seekPercent(1)), .seeking, .shortcutSeekPercent),
        row(.char("2"), .keyMap(.seekPercent(2)), .seeking, .shortcutSeekPercent),
        row(.char("3"), .keyMap(.seekPercent(3)), .seeking, .shortcutSeekPercent),
        row(.char("4"), .keyMap(.seekPercent(4)), .seeking, .shortcutSeekPercent),
        row(.char("5"), .keyMap(.seekPercent(5)), .seeking, .shortcutSeekPercent),
        row(.char("6"), .keyMap(.seekPercent(6)), .seeking, .shortcutSeekPercent),
        row(.char("7"), .keyMap(.seekPercent(7)), .seeking, .shortcutSeekPercent),
        row(.char("8"), .keyMap(.seekPercent(8)), .seeking, .shortcutSeekPercent),
        row(.char("9"), .keyMap(.seekPercent(9)), .seeking, .shortcutSeekPercent),
        // Volume and audio
        row(.plain(.up), .menu(.volumeUp), .volume, .shortcutVolumeUp),
        row(.plain(.up), .keyMap(.volumeStep(direction: 1)), .volume, .shortcutVolumeUp),
        row(.plain(.down), .menu(.volumeDown), .volume, .shortcutVolumeDown),
        row(.plain(.down), .keyMap(.volumeStep(direction: -1)), .volume, .shortcutVolumeDown),
        row(.char("m"), .keyMap(.toggleMute), .volume, .shortcutMute),
        row(.char("a"), .keyMap(.cycleAudio), .volume, .shortcutCycleAudio),
        row(KeyChord(modifiers: .shift, key: .char("g")), .keyMap(.audioDelay(step: -DelayFormat.audioStep)), .volume, .shortcutAudioDelay),
        row(KeyChord(modifiers: .shift, key: .char("h")), .keyMap(.audioDelay(step: DelayFormat.audioStep)), .volume, .shortcutAudioDelay),
        row(.char("d"), .keyMap(.toggleClearerDialogue), .volume, .clearerDialogue),
        // Subtitles
        row(.char("c"), .keyMap(.toggleSubtitles), .subtitles, .shortcutToggleSubtitles),
        row(.char("s"), .keyMap(.cycleSubtitles), .subtitles, .shortcutCycleSubtitles),
        row(.char("g"), .keyMap(.subtitleDelay(step: -DelayFormat.subtitleStep)), .subtitles, .shortcutSubDelay),
        row(.char("h"), .keyMap(.subtitleDelay(step: DelayFormat.subtitleStep)), .subtitles, .shortcutSubDelay),
        // Window
        row(.plain(.returnKey), .keyMap(.toggleFullscreen), .window, .accFullscreen),
        row(.char("f", [.command, .control]), .menu(.fullscreen), .window, .accFullscreen),
        row(.char("f"), .keyMap(.toggleFullscreen), .window, .accFullscreen),
        row(.plain(.escape), .keyMap(.leaveFullscreen), .window, .accWindowed),
        row(.char("i"), .menu(.pictureInPicture), .window, .pictureInPicture),
        row(.char("i"), .keyMap(.togglePip), .window, .pictureInPicture),
        // Video
        row(.char("z"), .menu(.fillScreen), .video, .shortcutFillScreen),
        row(.char("z"), .keyMap(.toggleFillScreen), .video, .shortcutFillScreen),
        // 360 video
        row(KeyChord(modifiers: .option, key: .left), .keyMap(.look(yaw: -1, pitch: 0)), .view360, .shortcutLook),
        row(KeyChord(modifiers: .option, key: .right), .keyMap(.look(yaw: 1, pitch: 0)), .view360, .shortcutLook),
        row(KeyChord(modifiers: .option, key: .up), .keyMap(.look(yaw: 0, pitch: 1)), .view360, .shortcutLook),
        row(KeyChord(modifiers: .option, key: .down), .keyMap(.look(yaw: 0, pitch: -1)), .view360, .shortcutLook),
        row(.char("+", .command), .keyMap(.zoomView(steps: 1)), .view360, .shortcutZoomIn),
        row(.char("-", .command), .keyMap(.zoomView(steps: -1)), .view360, .shortcutZoomOut),
        row(.char("r"), .menu(.resetView), .view360, .resetView),
        row(.char("r"), .keyMap(.resetView), .view360, .resetView),
        // Images
        row(.plain(.left), .keyMap(.previousFile), .images, .accPrevious, scope: .image),
        row(.plain(.right), .keyMap(.nextFile), .images, .accNext, scope: .image),
        row(.plain(.space), .keyMap(.toggleSlideshow), .images, .shortcutSlideshow),
        row(.char("z"), .keyMap(.imageToggleActualSize), .images, .shortcutZoomToggle),
        row(.char("+"), .keyMap(.imageZoom(steps: 1)), .images, .shortcutZoomIn),
        row(.char("+", .command), .keyMap(.imageZoom(steps: 1)), .images, .shortcutZoomIn),
        row(.char("-"), .keyMap(.imageZoom(steps: -1)), .images, .shortcutZoomOut),
        row(.char("-", .command), .keyMap(.imageZoom(steps: -1)), .images, .shortcutZoomOut),
        row(.char("0", .command), .keyMap(.imageResetView), .images, .shortcutZoomFit),
        row(.char("r"), .keyMap(.rotateStep(1)), .images, .rotateClockwise),
        row(KeyChord(modifiers: .shift, key: .char("r")), .keyMap(.rotateStep(-1)), .images, .rotateCounterclockwise),
        row(.char("i"), .keyMap(.showImageInfo), .images, .shortcutImageInfo, scope: .image),
        row(.char("l"), .keyMap(.toggleMotion), .images, .shortcutMotion),
        // 3D models (⌥ + arrows turn the model too: they are listed with the 360 keys)
        row(.plain(.left), .keyMap(.previousFile), .models, .accPrevious, scope: .model),
        row(.plain(.right), .keyMap(.nextFile), .models, .accNext, scope: .model),
        row(.plain(.space), .keyMap(.toggleTurntable), .models, .modelAutoRotate),
        row(.char("w"), .keyMap(.toggleWireframe), .models, .modelWireframe),
        row(.char("i"), .keyMap(.showImageInfo), .models, .imageInfo, scope: .model),
        row(.char("+"), .keyMap(.modelZoom(steps: 1)), .models, .shortcutZoomIn),
        row(.char("+", .command), .keyMap(.modelZoom(steps: 1)), .models, .shortcutZoomIn),
        row(.char("-"), .keyMap(.modelZoom(steps: -1)), .models, .shortcutZoomOut),
        row(.char("-", .command), .keyMap(.modelZoom(steps: -1)), .models, .shortcutZoomOut),
        row(.char("0", .command), .keyMap(.modelResetView), .models, .resetView),
        // General
        row(.char("o", .command), .menu(.open), .general, .openFile),
        row(.char("l", .command), .menu(.openAddress), .general, .menuAddress),
        row(.char("v", .command), .keyMap(.pasteAddress), .general, .shortcutPasteAddress),
        row(.char("i", .command), .menu(.statistics), .general, .statisticsTitle),
        row(.char("s", [.command, .shift]), .menu(.screenshot), .general, .menuScreenshot),
        row(.char(",", .command), .menu(.settings), .general, .settingsTitle),
        row(.plain(.function(1)), .menu(.shortcuts), .general, .shortcutsTitle),
        row(.char("w", .command), .menu(.close), .general, .macClose),
        row(.char("q", .command), .system, .general, .shortcutQuit),
        // The context menu from the keyboard: ⇧F10 (with fn on a laptop), the Menu key of a PC keyboard, ⌃↩.
        row(KeyChord(modifiers: .shift, key: .function(10)), .keyMap(.showContextMenu), .general, .shortcutContextMenu),
        row(.plain(.contextMenu), .keyMap(.showContextMenu), .general, .shortcutContextMenu),
        row(KeyChord(modifiers: .control, key: .returnKey), .keyMap(.showContextMenu), .general, .shortcutContextMenu),
        // Keyboard focus over the bar
        row(.plain(.tab), .barFocus, .focus, .shortcutMoveFocus),
        row(KeyChord(modifiers: .shift, key: .tab), .barFocus, .focus, .shortcutMoveFocus),
        row(.plain(.space), .barFocus, .focus, .shortcutActivate),
        row(.plain(.returnKey), .barFocus, .focus, .shortcutActivate),
    ]

    /// The chord of a menu command, for its key equivalent.
    static func chord(of command: MenuCommand) -> KeyChord? {
        for binding in all {
            if case .menu(let c) = binding.handler, c == command { return binding.chord }
        }
        return nil
    }
}

extension MenuCommand {
    /// The mode the key of a menu command acts in: playback, seeking, volume and speed are for video and audio; the
    /// rest (opening, settings, window, repeat, previous and next file) work everywhere.
    var keyScope: KeyScope {
        switch self {
        case .playPause, .seekForward, .seekBack, .nextChapter, .previousChapter, .speedUp, .speedDown, .speedReset,
             .volumeUp, .volumeDown, .repeatAb, .fillScreen, .resetView, .pictureInPicture:
            .timed
        default:
            .any
        }
    }
}
