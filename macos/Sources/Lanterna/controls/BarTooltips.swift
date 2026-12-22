import Foundation
import LanternaCore

/// What a hovered bar control says in its tooltip: the name of what a click does, with the key that does the same
/// in brackets (`tooltip_for_widget` in `windows/src/controls/scrub.rs`).
enum BarTooltips {
    enum Kind: Equatable {
        case previous, playPause, next, mute, subtitles, settings, pip, cast, fullscreen, time, restore, close
        case zoom, rotate, slideshow, info, motion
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
        /// The keys that act: those of video and audio, or those of a picture.
        var scope: KeyScope = .timed
    }

    /// The tooltip of `kind`, never empty.
    static func text(_ kind: Kind, _ c: Context) -> String {
        switch kind {
        case .previous: withKey(Strings.previousFile, .previousFile, c.scope)
        case .playPause: withKey(c.ended ? Strings.text(.accReplay) : c.paused ? Strings.play : Strings.pause, .togglePause, c.scope)
        case .next: withKey(Strings.nextFile, .nextFile, c.scope)
        case .mute: withKey(c.muted ? Strings.unmute : Strings.mute, .toggleMute, c.scope)
        case .subtitles: c.hasSubtitles ? withKey(Strings.subtitles, .toggleSubtitles, c.scope) : Strings.text(.subtitlesUnavailable)
        case .settings: Strings.settingsTitle
        case .pip: withKey(Strings.pictureInPicture, .togglePip, c.scope)
        case .cast: Strings.text(.accCast)
        case .fullscreen: withKey(c.fullscreen ? Strings.windowed : Strings.fullscreen, .toggleFullscreen, c.scope)
        case .time: Strings.text(c.showRemaining ? .showElapsedTime : .showRemainingTime)
        case .restore: Strings.pipRestore
        case .close: Strings.pipClose
        case .zoom: withKey(Strings.text(c.zoomed ? .zoomFit : .zoomActual), .imageToggleActualSize, c.scope)
        case .rotate: withKey(Strings.text(.rotateClockwise), .rotateStep(1), c.scope)
        case .slideshow: withKey(Strings.text(c.slideshowOn ? .slideshowStop : .slideshowStart), .toggleSlideshow, c.scope)
        case .info: withKey(Strings.text(.imageInfo), .showImageInfo, c.scope)
        case .motion: withKey(Strings.text(c.motionOn ? .motionStop : .motionPlay), .toggleMotion, c.scope)
        }
    }

    /// `label` with the key of the core's table that does what `command` does.
    private static func withKey(_ label: String, _ command: Command, _ scope: KeyScope) -> String {
        Strings.handOverTexts()
        guard let key = tooltipKey(command: command, scope: scope) else { return label }
        return Strings.format(.barTooltipWithKey, ["label": label, "key": key])
    }
}
