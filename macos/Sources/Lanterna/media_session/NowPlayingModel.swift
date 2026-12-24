import Foundation
import LanternaCore
import MediaPlayer

/// What the system integrations (Now Playing, the Dock menu) need to know about playback.
/// Pure data, so what is published and shown can be tested without the system.
struct MediaSnapshot: Equatable {
    var hasMedia = false
    /// The media title, or the file name when the file has none.
    var title = ""
    var artist: String?
    var album: String?
    var duration = 0.0
    var position = 0.0
    var paused = false
    var ended = false
    var speed = 1.0
    var hasPrevious = false
    var hasNext = false
    /// What the open file offers: a picture has no play/pause and, unless it is an animation, no time. Its `session`
    /// decides how Now Playing presents it.
    var profile = defaultMediaProfile()
    /// The picture is in motion: the slideshow of pictures runs, or the clip of a motion photo plays.
    var slideshow = false

    var playing: Bool { hasMedia && profile.playPause && !paused && !ended }

    /// The title shown for a file: its media title, else the file name.
    static func title(mediaTitle: String?, path: String) -> String {
        if let mediaTitle, !mediaTitle.isEmpty { return mediaTitle }
        return SourceName.display(path)
    }
}

enum NowPlayingModel {
    /// The Now Playing dictionary for a state; nil when nothing plays (the entry is cleared).
    static func info(for s: MediaSnapshot) -> [String: Any]? {
        guard s.hasMedia else { return nil }
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: s.title,
            MPNowPlayingInfoPropertyMediaType: mediaType(of: s.profile.session).rawValue,
        ]
        // A still picture has no time and nothing to play or pause.
        if s.profile.timeline {
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = max(0, s.position)
            info[MPNowPlayingInfoPropertyDefaultPlaybackRate] = 1.0
        }
        if s.profile.playPause { info[MPNowPlayingInfoPropertyPlaybackRate] = s.playing ? s.speed : 0.0 }
        if let artist = s.artist, !artist.isEmpty { info[MPMediaItemPropertyArtist] = artist }
        if let album = s.album, !album.isEmpty { info[MPMediaItemPropertyAlbumTitle] = album }
        if s.profile.timeline, s.duration > 0 { info[MPMediaItemPropertyPlaybackDuration] = s.duration }
        return info
    }

    /// How the system lists the file: music as audio, a video or a picture as video.
    static func mediaType(of session: SessionKind) -> MPNowPlayingInfoMediaType {
        switch session {
        case .music: .audio
        case .video, .picture: .video
        }
    }

    /// The clock the system extrapolates from is re-sent at least this often while playing.
    static let heartbeat: TimeInterval = 5
    /// A position this far from where playback should be counts as a seek.
    static let seekTolerance = 1.5
    /// Where the artwork is taken from, as a fraction of the duration.
    static let artworkFraction = 0.1
    static let skipSeconds = 10.0

    /// When the timeline was last sent.
    struct Sent: Equatable {
        var at: Date
        var position: Double
        var playing: Bool
        var speed: Double
    }

    /// Whether the elapsed time must be sent again: the first time, on play/pause or speed changes,
    /// on a seek, and as a heartbeat while playing. Not on every position update.
    static func timelineDue(last: Sent?, now: Date, state s: MediaSnapshot) -> Bool {
        guard s.profile.timeline else { return last == nil && s.hasMedia }
        guard s.hasMedia else { return false }
        guard let last else { return true }
        let elapsed = now.timeIntervalSince(last.at)
        let expected = last.playing ? last.position + elapsed * last.speed : last.position
        return last.playing != s.playing || last.speed != s.speed
            || abs(s.position - expected) > seekTolerance
            || (s.playing && elapsed > heartbeat)
    }

    /// The position a skip lands on, kept inside the file.
    static func skipTarget(from position: Double, by delta: Double, duration: Double) -> Double {
        let target = position + delta
        return duration > 0 ? min(max(0, target), duration) : max(0, target)
    }

    /// Where the artwork thumbnail is taken, nil when the file has no usable duration.
    /// A file gets a picture for the system's player; an address only when the core allows previews for it, so the
    /// second connection it needs is never made for a stream that cannot be read ahead.
    static func wantsArtwork(path: String, previewAllowed: Bool) -> Bool {
        !SourceName.isAddress(path) || previewAllowed
    }

    static func artworkSeconds(duration: Double) -> Double? {
        duration > 0 ? duration * artworkFraction : nil
    }
}

/// What a Dock menu item does.
enum DockAction: Equatable {
    case togglePause, nextFile, previousFile
}

struct DockItem: Equatable {
    var title: String
    var action: DockAction?
    var enabled: Bool
}

enum DockMenuModel {
    /// The items for a state: nothing while no file is open (the system adds its own entries),
    /// otherwise the current title (disabled), then play/pause and the file neighbours.
    static func items(for s: MediaSnapshot) -> [DockItem] {
        guard s.hasMedia else { return [] }
        return [
            DockItem(title: s.title, action: nil, enabled: false),
            s.profile.playPause ? DockItem(title: s.playing ? Strings.pause : Strings.play, action: .togglePause, enabled: true) : nil,
            DockItem(title: Strings.nextFile, action: .nextFile, enabled: s.hasNext),
            DockItem(title: Strings.previousFile, action: .previousFile, enabled: s.hasPrevious),
        ].compactMap { $0 }
    }
}
