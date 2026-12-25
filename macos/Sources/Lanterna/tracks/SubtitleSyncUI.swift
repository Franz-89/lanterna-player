import AppKit
import LanternaCore

/// The window side of "synchronize with audio": starts and cancels the core's run, shows its percentage in the pill
/// above the subtitles, words the result, and undoes it. The alignment itself runs in the core on a thread of its
/// own and never changes the subtitle file; the core refuses to apply a result that belongs to another file or other
/// tracks, and this class cancels the run when the file, the audio or the subtitle change.
final class SubtitleSyncUI: @unchecked Sendable {
    private unowned let controls: ControlsController
    private var sync: SubtitleSync?
    private let lock = NSLock()
    /// The percentage of the run that is going; `nil` without one. Main thread.
    private(set) var progress: UInt8?
    /// How many times the subtitle was marked as chosen by the user (a result being applied, an undo).
    private(set) var userChoices = 0
    /// The core's number of the run that is going (0 before it answered): a late percentage of an earlier run is dropped.
    private var runId: UInt64 = 0
    /// The file the run belongs to (a result for another file is dropped).
    private var runPath: String?
    /// The file of the last run: its result is still told when a cancel came at the last moment.
    private var lastPath: String?

    /// Taken on the main thread: `ready` runs on the worker and must not be the first to touch a lazy property.
    private let speech: SpeechUI

    init(controls: ControlsController) {
        speech = controls.speech
        self.controls = controls
    }

    var isRunning: Bool { progress != nil }

    // MARK: What can be done (main thread)

    /// Whether the subtitle shown can be synchronized now.
    var isAvailable: Bool {
        guard let info = controls.info, controls.hasMedia, controls.profile.subtitles, !controls.cast.isActive,
            controls.player?.loading != true else { return false }
        return subtitleSyncAvailable(
            path: info.path, tracks: info.tracks, audioTrack: controls.state.audioTrack,
            subtitleTrack: controls.state.subtitleTrack, insta360Preview: info.insta360Preview)
    }

    /// The menu entry: starts a run, or cancels the one that is going.
    func toggle() {
        if isRunning { return cancel(announce: true) }
        guard isAvailable, !controls.canUndoSync, let info = controls.info, let ffi = controls.player?.player else { return }
        guard let ffmpeg = FfmpegLocator.find() else { return controls.osd(Strings.text(.speechErrorFfmpeg), severity: .error) }
        let sync = lock.withLock { () -> SubtitleSync in
            if let existing = self.sync { return existing }
            let created = SubtitleSync(player: ffi, ffmpegPath: ffmpeg, cacheDir: nil, observer: Forward(self))
            self.sync = created
            return created
        }
        beginRun(path: info.path)
        guard let run = sync.start(path: info.path, title: Strings.text(.subtitleSyncTrack)) else { return clear() }
        runId = run
    }

    /// The run of `path` is under way: the pill shows 0%.
    func beginRun(path: String) {
        runPath = path
        lastPath = path
        show(0)
    }

    /// Stops the run without a word, for a file or a track that changes (any thread).
    func tracksChanged() {
        let sync = lock.withLock { self.sync }
        sync?.cancel()
        DispatchQueue.main.async { [self] in
            if isRunning { clear() }
        }
    }

    /// The window closes or the app quits: nothing may keep running (any thread).
    func shutdown() { tracksChanged() }

    func cancel(announce: Bool) {
        guard isRunning else { return }
        lock.withLock { sync }?.cancel()
        clear()
        if announce { controls.osd(Strings.text(.subtitleSyncCancelled)) }
    }

    /// The synchronized copy goes back to the original.
    func undo() {
        guard controls.canUndoSync, let path = controls.info?.path, let player = controls.player else { return }
        userChoices += 1
        controls.speech.userChoseSubtitle()
        player.undoSubtitleSync(path: path) { [weak self] undone in
            guard let self, controls.info?.path == path else { return }
            if undone {
                controls.reloadSubtitlePreferences()
                controls.osd(Strings.text(.subtitleSyncUndone))
            } else {
                controls.osd(Strings.text(.subtitleSyncFailed), severity: .warning)
            }
        }
    }

    // MARK: The pill

    private func show(_ percent: UInt8) {
        progress = percent
        let text = Strings.format(.subtitleSyncProgress, ["percent": "\(percent)"])
        controls.syncWorkingText = text
        controls.updateWorking()
        // Where the pill has no room (a small window, picture in picture, an audio file) the words come as a notice.
        if !controls.view.working.hasRoom { controls.osd(text) }
    }

    private func clear() {
        progress = nil
        runPath = nil
        runId = 0
        controls.syncWorkingText = nil
        controls.updateWorking()
    }

    // MARK: What the core reports (worker thread, through `Forward`)

    func ready() {
        DispatchQueue.main.async { [self] in userChoices += 1 }
        // A choice of the user: automatic translation leaves the subtitles of this file alone from now on.
        speech.userChoseSubtitle()
    }

    func progress(run: UInt64, percent: UInt8) {
        DispatchQueue.main.async { [self] in
            guard run == runId, isRunning, controls.info?.path == runPath else { return }
            show(percent)
        }
    }

    func finished(outcome: SubtitleSyncOutcome) {
        DispatchQueue.main.async { [self] in
            if case .done(let shiftMs, let variable, let losesStyling) = outcome {
                // The synchronized track is in the player, even when the user cancelled at the last moment.
                let path = lastPath
                if isRunning { clear() }
                guard controls.info?.path == path else { return }
                controls.reloadSubtitlePreferences()
                var message = Strings.format(
                    variable ? .subtitleSyncVariable : .subtitleSyncShifted, ["value": DelayFormat.text(Int(shiftMs))])
                if losesStyling { message += "\n" + Strings.text(.subtitleSyncStyleLost) }
                controls.osd(message)
                return
            }
            guard isRunning, controls.info?.path == runPath else { return }
            clear()
            if case .refused(let reason) = outcome { refused(reason) }
        }
    }

    private func refused(_ reason: SubtitleSyncRefusal) {
        if reason == .missingFfmpeg { return controls.osd(Strings.text(.speechErrorFfmpeg), severity: .error) }
        let why: Key =
            switch reason {
            case .noSpeech: .subtitleSyncNoSpeech
            case .cueRange: .subtitleSyncCueRange
            case .poorMatch: .subtitleSyncPoorMatch
            case .tracksChanged: .subtitleSyncTracksChanged
            default: .subtitleSyncReadFailed
            }
        controls.osd(Strings.format(.subtitleSyncRefused, ["reason": Strings.text(why)]), severity: .warning)
    }
}

/// What the core's thread holds: it does not keep the window side alive.
private final class Forward: SubtitleSyncObserver, @unchecked Sendable {
    weak var target: SubtitleSyncUI?
    init(_ target: SubtitleSyncUI) { self.target = target }
    func progress(run: UInt64, percent: UInt8) { target?.progress(run: run, percent: percent) }
    func ready() { target?.ready() }
    func finished(outcome: SubtitleSyncOutcome) { target?.finished(outcome: outcome) }
}
