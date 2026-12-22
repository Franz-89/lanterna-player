import Foundation

/// What a hovered bar control says in its tooltip: the name of what a click does, with the key that does the same
/// in brackets (`tooltip_for_widget` in `windows/src/controls/scrub.rs`).
enum BarTooltips {
    enum Kind: Equatable {
        case previous, playPause, next, mute, subtitles, settings, pip, cast, fullscreen, time, restore, close
        case zoom, rotate, slideshow, info, motion
        case resetView, turntable, wireframe
    }

    /// The facts the wording depends on.
    struct Context: Equatable {
        var paused = false
        var ended = false
        var muted = false
        var hasSubtitles = false
        var fullscreen = false
        var showRemaining = false
        var zoomed = false
        var slideshowOn = false
        var motionOn = false
    }

    /// The tooltip of `kind`, never empty.
    static func text(_ kind: Kind, _ c: Context) -> String {
        switch kind {
        case .previous: withKey(Strings.previousFile, .previousFile)
        case .playPause: withKey(c.ended ? Strings.text(.accReplay) : c.paused ? Strings.play : Strings.pause, .togglePause)
        case .next: withKey(Strings.nextFile, .nextFile)
        case .mute: withKey(c.muted ? Strings.unmute : Strings.mute, .toggleMute)
        case .subtitles: c.hasSubtitles ? withKey(Strings.subtitles, .toggleSubtitles) : Strings.text(.subtitlesUnavailable)
        case .settings: Strings.settingsTitle
        case .pip: withKey(Strings.pictureInPicture, .togglePip)
        case .cast: Strings.text(.accCast)
        case .fullscreen: withKey(c.fullscreen ? Strings.windowed : Strings.fullscreen, .toggleFullscreen)
        case .time: Strings.text(c.showRemaining ? .showElapsedTime : .showRemainingTime)
        case .restore: Strings.pipRestore
        case .close: Strings.pipClose
        case .zoom: withKey(Strings.text(c.zoomed ? .zoomFit : .zoomActual), .imageToggleActualSize)
        case .rotate: withKey(Strings.text(.rotateClockwise), .rotateStep(1))
        case .slideshow: withKey(Strings.text(c.slideshowOn ? .slideshowStop : .slideshowStart), .toggleSlideshow)
        case .info: withKey(Strings.text(.imageInfo), .showImageInfo)
        case .motion: withKey(Strings.text(c.motionOn ? .motionStop : .motionPlay), .toggleMotion)
        case .resetView: withKey(Strings.resetView, .modelResetView)
        case .turntable: withKey(Strings.text(.modelAutoRotate), .toggleTurntable)
        case .wireframe: withKey(Strings.text(.modelWireframe), .toggleWireframe)
        }
    }

    private static func withKey(_ label: String, _ action: KeyAction) -> String {
        guard let key = keyHint(for: action) else { return label }
        return Strings.format(.barTooltipWithKey, ["label": label, "key": key])
    }

    /// The key to show for `action`: a plain letter when there is one, else the first key of the table. A lone
    /// letter is written small ("k"); symbols stand together as the Mac writes them ("⌘F").
    static func keyHint(for action: KeyAction) -> String? {
        let bindings = KeyBindings.all.filter { binding in
            if case .keyMap(let found) = binding.handler { return found == action }
            return false
        }
        let plainLetter = bindings.first { binding in
            if case .char = binding.chord.key { return binding.chord.modifiers.isEmpty }
            return false
        }
        guard let chord = (plainLetter ?? bindings.first)?.chord else { return nil }
        let joined = chord.caps(spoken: false).joined()
        return chord.modifiers.isEmpty && joined.count == 1 ? joined.lowercased() : joined
    }
}
