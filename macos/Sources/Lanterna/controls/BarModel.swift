import Foundation

/// What the bottom bar shows; built by the controls controller from the playback state
/// (`BarView` in `windows/src/controls/bottom_bar.rs`).
struct BarModel: Equatable {
    var hasMedia = false
    var position = 0.0
    var duration = 0.0
    var buffered = 0.0
    var paused = false
    var ended = false
    var volume = 100.0
    var muted = false
    var hasPrevious = false
    var hasNext = false
    /// The file has subtitle tracks.
    var hasSubtitles = false
    var subtitlesOn = false
    /// The gear panel is open (the gear is turned).
    var gearOpen = false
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
    /// A picture has no play/pause (a still) or no timeline (a still, or an animation without a duration).
    var hasPlayPause = true
    var hasTimeline = true
    /// The file can be shown in the small Picture-in-Picture window (the profile's `pip`).
    var canPip = true
    /// Picture bar: zoom works on this file, the picture is zoomed past Fit, a quarter turn works, the slideshow can start.
    var canZoom = false
    var zoomed = false
    var canRotate = false
    var canSlideshow = false
    var slideshowOn = false
    /// Picture bar: a picture is open, so its information can be shown, and the panel that shows it is open.
    var canInfo = false
    var infoOpen = false
    /// Picture bar: the picture has a clip to play (a motion photo), and the clip plays.
    var canMotion = false
    var motionOn = false
    /// 3D model bar: a model is open, the turntable turns it, and its wireframe is on.
    var canModel = false
    var turntableOn = false
    var wireframeOn = false
}
