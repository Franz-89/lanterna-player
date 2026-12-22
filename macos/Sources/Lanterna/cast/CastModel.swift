import Foundation
import LanternaCore

// The casting logic that needs no window: what the bar shows while the TV plays, the texts, and where
// `ffmpeg` is. The Windows counterparts are `cast_status_text`, `cast_menu_state`, `view_duration` and
// `bar_view` in `windows/src/cast/cast_ui.rs` and `app.rs`.

/// What the cast list needs to know (`CastMenu` on Windows).
struct CastMenuState: Equatable {
    var devices: [CastDeviceItem] = []
    var casting = false
    var searching = false
}

/// The "keep the subtitle style" entry of the Subtitles menu (`SubStyleMenu` on Windows).
struct SubStyleMenuState: Equatable {
    /// The selected subtitles are ASS/SSA and a TV is (or can be) cast to: the entry is shown.
    var shown = false
    /// The choice, kept for the session.
    var on = false
    /// No video encoder exists: the entry is greyed and says so.
    var noEncoder = false
}

enum CastModel {
    /// The playback state the window shows: while casting, the TV's position, duration, pause and volume
    /// (the local player is paused and silent behind it).
    static func overlay(_ local: PlaybackState, session: CastSessionInfo?) -> PlaybackState {
        guard let session else { return local }
        var state = local
        state.position = session.position
        if session.duration > 0 { state.duration = session.duration }
        state.paused = session.phase == .paused
        state.volume = session.volume
        state.muted = session.muted
        state.buffered = 0
        state.eofReached = false
        state.speed = 1
        // The TV's volume is the one in use, whatever the local output does.
        state.audioPassthrough = false
        return state
    }

    /// The word after "Casting to <TV>".
    static func phaseText(_ phase: CastPhase) -> String {
        switch phase {
        case .connecting: Strings.text(.castStateConnecting)
        case .waiting: Strings.text(.castStateWaiting)
        case .playing: Strings.text(.castStatePlaying)
        case .paused: Strings.text(.castStatePaused)
        case .error: Strings.text(.castStateError)
        }
    }

    /// The permanent line over the video while casting; empty otherwise.
    static func statusText(_ session: CastSessionInfo?) -> String {
        guard let session else { return "" }
        return Strings.format(.castStatus, ["name": session.deviceName, "state": phaseText(session.phase)])
    }

    /// A TV in the list: "Salotto", or "Salotto (OLED55C31LA)" when the model says more.
    static func deviceTitle(_ device: CastDeviceItem) -> String {
        device.model.isEmpty ? device.name : "\(device.name) (\(device.model))"
    }

    /// What a notice says, how serious it is and how long it stays (`nil`: the severity's own time).
    static func notice(_ notice: CastNotice) -> (text: String, severity: NoticeSeverity, hold: TimeInterval?) {
        switch notice {
        // Asking to accept is an instruction; the others say something does not work as it should.
        case .acceptHint: (Strings.text(.castHintAccept), .info, Theme.osdHoldLong)
        case .noConnection: (Strings.text(.castHintNoConnection), .warning, nil)
        case .subtitleUnavailable: (Strings.text(.castSubtitleUnavailable), .warning, nil)
        case .colorsDiffer: (Strings.text(.castColorsDiffer), .warning, nil)
        case .commandFailed: (Strings.text(.castCommandFailed), .error, nil)
        case .ended: (Strings.text(.castEnded), .info, Theme.osdHoldLong)
        case .stoppedOnTv: (Strings.text(.castStoppedOnTv), .info, Theme.osdHoldLong)
        case .lost: (Strings.text(.castLost), .error, nil)
        case .mayStillPlay: (Strings.text(.castMayStillPlay), .warning, nil)
        case .failed: (Strings.text(.castFailed), .error, nil)
        case .noEncoder: (Strings.text(.castNoEncoder), .error, nil)
        }
    }

    /// The quality choices of the settings row, in the order of its options.
    static let qualities: [CastQuality] = [.auto, .p1080, .p720, .p2160]

    static func qualityName(_ quality: CastQuality) -> String {
        switch quality {
        case .auto: Strings.text(.castQualityAuto)
        case .p1080: Strings.text(.castQuality1080)
        case .p720: Strings.text(.castQuality720)
        case .p2160: Strings.text(.castQuality2160)
        }
    }
}

/// Where the `ffmpeg` that converts videos for the TV is: next to the bundled libmpv (`Contents/Frameworks`, or
/// `Contents/MacOS`), `LANTERNA_FFMPEG` to override, and in a debug build Homebrew's. None found: files the TV
/// plays as they are still cast, the others report that they cannot be converted.
enum FfmpegLocator {
    static let debugFallbacks = ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"]

    static func find(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        bundle: Bundle = .main,
        debug: Bool = isDebugBuild,
        exists: (String) -> Bool = { FileManager.default.isExecutableFile(atPath: $0) }
    ) -> String? {
        var candidates: [String] = []
        if let override = environment["LANTERNA_FFMPEG"] { candidates.append(override) }
        if let frameworks = bundle.privateFrameworksURL { candidates.append(frameworks.appendingPathComponent("ffmpeg").path) }
        if let macOS = bundle.executableURL?.deletingLastPathComponent() { candidates.append(macOS.appendingPathComponent("ffmpeg").path) }
        if debug { candidates += debugFallbacks }
        return candidates.first(where: exists)
    }

    static var isDebugBuild: Bool {
        #if DEBUG
        true
        #else
        false
        #endif
    }
}
