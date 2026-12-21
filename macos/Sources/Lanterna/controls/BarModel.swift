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
    /// The settings panel is open (the gear is turned).
    var settingsOpen = false
    /// A TV is known: the cast button is shown.
    var castAvailable = false
    /// The window is a remote control for a TV.
    var casting = false
    var fullscreen = false
    var showRemaining = false
    /// Chapter start times in seconds.
    var chapters: [Double] = []
    /// The A-B repeat, drawn on the seek bar.
    var abLoop = AbLoop.off
}
