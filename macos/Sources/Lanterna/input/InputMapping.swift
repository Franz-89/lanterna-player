import AppKit
import LanternaCore

/// What a key press asks the player to do. The table is `KeyBindings.swift`.
enum KeyAction: Equatable {
    case togglePause
    case toggleFullscreen
    case leaveFullscreen
    case togglePip
    /// ← / → : the configured seek step, in the given direction.
    case seekStep(direction: Int)
    /// J / L : a fixed number of seconds.
    case seekSeconds(Double)
    /// ⇧← / ⇧→ : one frame when paused, a minute otherwise.
    case frameOrMinute(forward: Bool)
    /// ↑ / ↓ : the configured volume step.
    case volumeStep(direction: Int)
    case toggleMute
    case cycleSubtitles
    /// C : subtitles off, or back on with the track used last.
    case toggleSubtitles
    case cycleAudio
    /// G / H : subtitle delay by `step` milliseconds.
    case subtitleDelay(step: Int)
    /// ⇧G / ⇧H : audio delay by `step` milliseconds.
    case audioDelay(step: Int)
    /// D : clearer dialogue on or off.
    case toggleClearerDialogue
    /// B : sets the A point, then the B point of the A-B repeat, then clears it.
    case repeatAb
    /// Z : fills the window with the picture, cropping the black bars.
    case toggleFillScreen
    case nextFile
    case previousFile
    /// 0–9 : jump to that tenth of the duration (0 is the start).
    case seekPercent(Int)
    /// , / . : one frame back or forward, only while paused.
    case frameStep(forward: Bool)
    /// < / > (⇧, ⇧.) : one speed step (a quarter) down or up.
    case speedStep(direction: Int)
    /// ⌥ + arrows (360 video only): turn the view by 15 degrees, `yaw` right (+) and `pitch` up (+).
    case look(yaw: Int, pitch: Int)
    /// ⌘+ / ⌘− (360 video only): narrower (+1) or wider (−1) field of view.
    case zoomView(steps: Int)
    /// R (360 video only): back to the initial view.
    case resetView
    /// X : skips the intro, recap, credits or preview being played.
    case skipChapter
    /// ⇧X : marks where the intro of the series starts, then where it ends.
    case markIntro
    /// T : the sleep timer's next setting.
    case cycleSleepTimer
    /// ⌘V : plays the address on the clipboard.
    case pasteAddress
    /// ⇧F10, the Menu key, ⌃↩ : the context menu, at the focused control or the middle of the video.
    case showContextMenu
    /// Space (images): starts or stops the slideshow.
    case toggleSlideshow
    /// Z (images): fit the window, or the picture's own size.
    case imageToggleActualSize
    /// + / − and ⌘+ / ⌘− (images): zoom in (+1) or out (−1) by one step around the middle.
    case imageZoom(steps: Int)
    /// ⌘0 (images): back to fit.
    case imageResetView
    /// R / ⇧R (images): a quarter turn clockwise (+1) or counterclockwise (−1).
    case rotateStep(Int)
    /// I (images and 3D models): opens or closes the information panel of the picture or the model.
    case showImageInfo
    /// L (images with a clip): plays the motion of a photo once, or brings the picture back.
    case toggleMotion
    /// + / − and ⌘+ / ⌘− (3D models): zoom in (+1) or out (−1) by one step around the middle.
    case modelZoom(steps: Int)
    /// ⌘0 (3D models): back to the first view.
    case modelResetView
    /// Space (3D models): the turntable starts or stops.
    case toggleTurntable
    /// W (3D models): the wireframe is on or off.
    case toggleWireframe

    /// The mode the key acts in: images and models have their own keys, video and the empty window the timed ones; the
    /// look keys work on any picture shown as 360 and turn a model. `showImageInfo` is `.any` because it is the key of
    /// both an image and a model; only `imageAction` and `modelAction` produce it, and video's I stays Picture-in-Picture.
    var scope: KeyScope {
        switch self {
        case .toggleSlideshow, .imageToggleActualSize, .imageZoom, .imageResetView, .rotateStep, .toggleMotion: .image
        case .modelZoom, .modelResetView, .toggleTurntable, .toggleWireframe: .model
        case .togglePause, .toggleFullscreen, .leaveFullscreen, .frameOrMinute, .frameStep, .nextFile, .previousFile,
             .pasteAddress, .showContextMenu, .look, .showImageInfo: .any
        default: .timed
        }
    }

    /// Whether the action belongs to 360 video: elsewhere the key is left alone.
    var needs360: Bool {
        switch self {
        case .look, .zoomView, .resetView: true
        default: false
        }
    }

    /// What the key does to a picture shown as a 360 view when it is one of the zoom and fit keys of a flat picture.
    var viewInstead: ViewInstead? {
        switch self {
        case .imageZoom(let steps): .zoom(steps: steps)
        case .imageToggleActualSize, .imageResetView, .rotateStep: .reset
        default: nil
        }
    }

    /// Whether holding the key repeats the action (seeking and volume do; toggles do not).
    var repeats: Bool {
        switch self {
        case .seekStep, .seekSeconds, .frameOrMinute, .frameStep, .volumeStep, .look, .zoomView, .subtitleDelay, .audioDelay, .imageZoom, .modelZoom: true
        default: false
        }
    }
}

/// The effect of a picture key on the 360 view of a picture: zoom it by the 360 key step, or go back to the first view.
enum ViewInstead: Equatable {
    case zoom(steps: Int)
    case reset
}

/// Key press to action. Pure: no AppKit state, so the table can be tested.
enum KeyMap {
    static let returnKey: UInt16 = 36, keypadEnter: UInt16 = 76, escape: UInt16 = 53
    /// F10 and the Menu key of a PC keyboard (`kVK_F10`, `kVK_ContextualMenu`).
    static let f10: UInt16 = 109, contextMenu: UInt16 = 110
    static let left: UInt16 = 123, right: UInt16 = 124, down: UInt16 = 125, up: UInt16 = 126
    static let space: UInt16 = 49

    /// `characters` is `charactersIgnoringModifiers`. Keys with ⌘, ⌃ or ⌥ are never ours (menu shortcuts
    /// and system ones) except ⌘V (the copied address) and the 360 keys: ⌥ + arrows and ⌘+ / ⌘− (⌃ + arrows belong to Mission
    /// Control's spaces); ⇧ only changes the arrows.
    static func action(
        keyCode: UInt16, characters: String?, modifiers: NSEvent.ModifierFlags, scope: KeyScope = .timed
    ) -> KeyAction? {
        let mods = modifiers.intersection([.command, .control, .option, .shift])
        let found = (scope == .image ? imageAction(keyCode: keyCode, characters: characters, modifiers: mods) : nil)
            ?? (scope == .model ? modelAction(keyCode: keyCode, characters: characters, modifiers: mods) : nil)
            ?? commonAction(keyCode: keyCode, characters: characters, modifiers: mods)
        guard let found, keyScopeMatches(binding: found.scope, active: scope) else { return nil }
        return found
    }

    /// The keys of images: previous and next picture, the slideshow, zoom, rotation, the information and the motion
    /// of a photo. They shadow the keys of the same name in video (arrows, Space, Z, R, I, L, + and −).
    private static func imageAction(keyCode: UInt16, characters: String?, modifiers mods: NSEvent.ModifierFlags) -> KeyAction? {
        let plain = mods.isEmpty, shift = mods == [.shift]
        if plain {
            switch keyCode {
            case left: return .previousFile
            case right: return .nextFile
            case space: return .toggleSlideshow
            default: break
            }
        }
        guard let key = characters?.lowercased(), key.count == 1 else { return nil }
        if mods == [.command] && key == "0" { return .imageResetView }
        guard plain || shift || mods == [.command] || mods == [.command, .shift] else { return nil }
        switch key {
        case "+", "=": return .imageZoom(steps: 1)
        case "-", "_": return .imageZoom(steps: -1)
        default: break
        }
        guard plain || shift else { return nil }
        switch key {
        case "z": return plain ? .imageToggleActualSize : nil
        case "r": return .rotateStep(plain ? 1 : -1)
        case "i": return plain ? .showImageInfo : nil
        case "l": return plain ? .toggleMotion : nil
        default: return nil
        }
    }

    /// The keys of 3D models: previous and next model, the turntable, zoom, the first view, the wireframe and the
    /// information. They shadow the keys of the same name in video (arrows, Space, + and −). The look keys (⌥ + arrows)
    /// are the common ones.
    private static func modelAction(keyCode: UInt16, characters: String?, modifiers mods: NSEvent.ModifierFlags) -> KeyAction? {
        let plain = mods.isEmpty
        if plain {
            switch keyCode {
            case left: return .previousFile
            case right: return .nextFile
            case space: return .toggleTurntable
            default: break
            }
        }
        guard let key = characters?.lowercased(), key.count == 1 else { return nil }
        if mods == [.command] && key == "0" { return .modelResetView }
        guard plain || mods == [.shift] || mods == [.command] || mods == [.command, .shift] else { return nil }
        switch key {
        case "+", "=": return .modelZoom(steps: 1)
        case "-", "_": return .modelZoom(steps: -1)
        default: break
        }
        switch key {
        case "w": return plain ? .toggleWireframe : nil
        case "i": return plain ? .showImageInfo : nil
        default: return nil
        }
    }

    private static func commonAction(
        keyCode: UInt16, characters: String?, modifiers mods: NSEvent.ModifierFlags
    ) -> KeyAction? {
        if let action = view360Action(keyCode: keyCode, characters: characters, modifiers: mods) { return action }
        if mods == [.command], characters?.lowercased() == "v" { return .pasteAddress }
        // ⌃↩ is the system's own shortcut for the context menu on macOS 15 and later; bound here so that it works
        // wherever the system leaves it to the app.
        if mods == [.control], keyCode == returnKey || keyCode == keypadEnter { return .showContextMenu }
        let shift = mods == [.shift]
        guard mods.isEmpty || shift else { return nil }
        switch keyCode {
        case returnKey, keypadEnter: return shift ? nil : .toggleFullscreen
        case escape: return shift ? nil : .leaveFullscreen
        case f10: return shift ? .showContextMenu : nil
        case contextMenu: return shift ? nil : .showContextMenu
        case left: return shift ? .frameOrMinute(forward: false) : .seekStep(direction: -1)
        case right: return shift ? .frameOrMinute(forward: true) : .seekStep(direction: 1)
        case up: return shift ? nil : .volumeStep(direction: 1)
        case down: return shift ? nil : .volumeStep(direction: -1)
        default: break
        }
        guard let key = characters?.lowercased(), key.count == 1 else { return nil }
        // `<` and `>` are ⇧, and ⇧. on a US keyboard; other layouts report the unshifted character.
        switch key {
        case "<": return .speedStep(direction: -1)
        case ">": return .speedStep(direction: 1)
        default: break
        }
        if shift {
            switch key {
            case ",": return .speedStep(direction: -1)
            case ".": return .speedStep(direction: 1)
            case "g": return .audioDelay(step: -DelayFormat.audioStep)
            case "h": return .audioDelay(step: DelayFormat.audioStep)
            case "x": return .markIntro
            default: return nil
            }
        }
        switch key {
        case "k": return .togglePause
        case "f": return .toggleFullscreen
        case "i": return .togglePip
        case "j": return .seekSeconds(-10)
        case "l": return .seekSeconds(10)
        case "m": return .toggleMute
        case "n": return .nextFile
        case "p": return .previousFile
        case "s": return .cycleSubtitles
        case "c": return .toggleSubtitles
        case ",": return .frameStep(forward: false)
        case ".": return .frameStep(forward: true)
        case "a": return .cycleAudio
        case "g": return .subtitleDelay(step: -DelayFormat.subtitleStep)
        case "h": return .subtitleDelay(step: DelayFormat.subtitleStep)
        case "d": return .toggleClearerDialogue
        case "b": return .repeatAb
        case "z": return .toggleFillScreen
        case "r": return .resetView
        case "x": return .skipChapter
        case "t": return .cycleSleepTimer
        default:
            if let digit = Int(key), (0...9).contains(digit) { return .seekPercent(digit) }
            return nil
        }
    }

    /// The keys with modifiers that only 360 video uses. ⌘+ may arrive as ⌘⇧= on some layouts.
    private static func view360Action(
        keyCode: UInt16, characters: String?, modifiers mods: NSEvent.ModifierFlags
    ) -> KeyAction? {
        if mods == [.option] {
            switch keyCode {
            case left: return .look(yaw: -1, pitch: 0)
            case right: return .look(yaw: 1, pitch: 0)
            case up: return .look(yaw: 0, pitch: 1)
            case down: return .look(yaw: 0, pitch: -1)
            default: return nil
            }
        }
        guard mods == [.command] || mods == [.command, .shift], let key = characters else { return nil }
        switch key {
        case "+", "=": return .zoomView(steps: 1)
        case "-", "_": return .zoomView(steps: -1)
        default: return nil
        }
    }
}

/// The subtitle tracks the C key brings back.
enum SubtitleToggle {
    /// The `(first, second)` tracks to show after the key. Both off when either is showing (or the file has no
    /// subtitle track). Otherwise the first track shown last when the file still has it, else the first track
    /// that is not the second one; the second comes back when it is still there and not the same track.
    static func pick(
        ids: [Int64], currentPrimary: Int64?, currentSecondary: Int64?, lastPrimary: Int64?, lastSecondary: Int64?
    ) -> (primary: Int64?, secondary: Int64?) {
        if currentPrimary != nil || currentSecondary != nil || ids.isEmpty { return (nil, nil) }
        let remembered = lastPrimary.flatMap { ids.contains($0) ? $0 : nil }
        let secondary = lastSecondary.flatMap { ids.contains($0) && $0 != remembered ? $0 : nil }
        let primary = remembered ?? ids.first { $0 != secondary } ?? ids.first
        return (primary, secondary == primary ? nil : secondary)
    }
}

/// Two-finger scrolling: which axis the gesture is on, and how far it has gone.
/// Directions are already corrected for natural scrolling: up and forward (right) are positive.
struct ScrollTracker {
    enum Axis { case vertical, horizontal }

    /// Points of vertical travel per volume step.
    static let pointsPerVolumeStep: CGFloat = 24
    /// Seconds of seek per point: proportional to the length of the file, within limits.
    static func secondsPerPoint(duration: Double) -> Double { min(max(duration / 1200, 0.05), 2) }

    private(set) var axis: Axis?
    private(set) var seekPoints: CGFloat = 0
    private var volumeRemainder: CGFloat = 0

    mutating func reset() {
        axis = nil
        seekPoints = 0
        volumeRemainder = 0
    }

    /// Adds a movement. The first one decides the axis for the whole gesture. Returns the whole volume
    /// steps now due (zero on the horizontal axis, where `seekPoints` grows instead).
    mutating func add(forward: CGFloat, up: CGFloat) -> Int {
        if axis == nil {
            guard forward != 0 || up != 0 else { return 0 }
            axis = abs(forward) > abs(up) ? .horizontal : .vertical
        }
        switch axis {
        case .horizontal:
            seekPoints += forward
            return 0
        default:
            volumeRemainder += up
            let steps = Int((volumeRemainder / Self.pointsPerVolumeStep).rounded(.towardZero))
            volumeRemainder -= CGFloat(steps) * Self.pointsPerVolumeStep
            return steps
        }
    }

    /// Where a seek gesture lands: the start plus the scroll distance, kept inside the file.
    func seekTarget(from start: Double, duration: Double) -> Double {
        min(max(start + Double(seekPoints) * Self.secondsPerPoint(duration: duration), 0), duration)
    }
}

/// Pinch: out enters fullscreen, in leaves it, once per gesture, after a small threshold so that a
/// brush of the trackpad does nothing.
struct PinchTracker {
    enum Result: Equatable { case enterFullscreen, leaveFullscreen }

    static let threshold: CGFloat = 0.25
    private var total: CGFloat = 0
    private var fired = false

    mutating func reset() {
        total = 0
        fired = false
    }

    mutating func add(_ magnification: CGFloat) -> Result? {
        guard !fired else { return nil }
        total += magnification
        if total >= Self.threshold {
            fired = true
            return .enterFullscreen
        }
        if total <= -Self.threshold {
            fired = true
            return .leaveFullscreen
        }
        return nil
    }
}

/// A press on the video that becomes a drag of the window once the pointer has moved far enough.
enum DragRule {
    static let threshold: CGFloat = 4

    static func isDrag(from start: NSPoint, to now: NSPoint) -> Bool {
        hypot(now.x - start.x, now.y - start.y) >= threshold
    }
}

/// What a local event monitor hands back to AppKit. `nil` means "consumed, deliver it to nobody".
/// The obvious `self?.handle(event) ?? event` cannot do that: optional chaining flattens a consumed (`nil`) answer
/// into the same `nil` as a missing owner, so `?? event` gave the key back and a key taken by the open settings panel
/// (Esc) also reached the player shortcuts (Esc left full screen). Only a missing owner passes the event on.
enum MonitorRouting {
    static func result<Owner: AnyObject, Event>(owner: Owner?, event: Event, handle: (Owner, Event) -> Event?) -> Event? {
        guard let owner else { return event }
        return handle(owner, event)
    }
}

/// What a turn of the wheel or a two-finger scroll does when no panel takes it.
enum WheelTarget: Equatable {
    case zoom, volume
    /// A flat picture (not shown as a 360 view): the wheel zooms around the pointer.
    case imageZoom
    /// A 3D model: the wheel zooms around the pointer, and with Shift it moves the model.
    case modelZoom

    /// Flat video, and the speaker button or volume slider, change the volume; elsewhere on a 360
    /// video the scroll zooms, and ⌘+scroll zooms even over those controls.
    static func of(is360: Bool, command: Bool, overVolumeControl: Bool, isImage: Bool = false, isModel: Bool = false) -> WheelTarget {
        if isModel { return .modelZoom }
        if isImage, !is360 { return .imageZoom }
        return is360 && (command || !overVolumeControl) ? .zoom : .volume
    }
}
