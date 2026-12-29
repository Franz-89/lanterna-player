import Foundation
import LanternaCore

/// What the bottom bar shows; built by the controls controller from the playback state
/// (`BarView` in `windows/src/controls/bottom_bar.rs`).
struct BarModel: Equatable {
    var hasMedia = false
    /// Another file was asked for and is not open yet.
    var loading = false
    /// What the kind of the open file allows.
    var profile = defaultMediaProfile()
    /// The picture is shown as a sphere.
    var is360 = false
    var position = 0.0
    var duration = 0.0
    var buffered = 0.0
    var paused = false
    /// The local file reached its end.
    var ended = false
    var volume = 100.0
    var muted = false
    var hasPrevious = false
    var hasNext = false
    /// The file has subtitle tracks.
    var hasSubtitles = false
    var subtitlesOn = false
    /// The file has no subtitle tracks and they can be generated: the button leads there.
    var canGenerateSubtitles = false
    /// The gear panel is open (the gear is turned).
    var gearOpen = false
    /// The transcript panel is open under the compact player.
    var transcriptOpen = false
    /// A TV is known: the cast button is shown.
    var castAvailable = false
    /// The window is a remote control for a TV.
    var casting = false
    var fullscreen = false
    var showRemaining = false
    /// The audio goes to a receiver, which has the volume: the screen reader finds the volume controls unavailable.
    var volumeBlocked = false
    /// Chapter start times in seconds.
    var chapters: [Double] = []
    /// The A-B repeat, drawn on the seek bar.
    var abLoop = AbLoop.off
    /// Picture bar: the picture is zoomed past Fit, the playlist has files for a slideshow, and it runs.
    var zoomed = false
    var canSlideshow = false
    var slideshowOn = false
    /// Picture bar: the panel with the information of the picture is open.
    var infoOpen = false
    /// Picture bar: the photo editor is open.
    var editOpen = false
    /// Picture bar: the picture has a clip to play (a motion photo), and the clip plays.
    var canMotion = false
    var motionOn = false
    /// The bar of a 3D model: the switches of the open one.
    var modelView: ModelViewState?

    /// What the core reads: which controls can be used, which are on, their names and tooltips.
    var facts: BarFacts {
        BarFacts(
            hasMedia: hasMedia, loading: loading, profile: profile, is360: is360, hasDuration: duration > 0, paused: paused,
            ended: ended, muted: muted, hasPrevious: hasPrevious, hasNext: hasNext, hasSubtitles: hasSubtitles,
            subtitlesOn: subtitlesOn, canGenerateSubtitles: canGenerateSubtitles, imageZoomed: zoomed,
            canSlideshow: canSlideshow, slideshow: slideshowOn,
            canMotion: canMotion, motion: motionOn, imageInfoOpen: infoOpen, editOpen: editOpen, model: modelView,
            gearOpen: gearOpen, castAvailable: castAvailable, casting: casting, transcriptOpen: transcriptOpen,
            fullscreen: fullscreen, showRemaining: showRemaining)
    }
}
