import AppKit
import LanternaCore

/// The window side of "synchronize with audio": starts and cancels the core's run, shows its percentage in the pill
/// above the subtitles, words the result, and undoes it. The alignment itself runs in the core on a thread of its
/// own and never changes the subtitle file; the core refuses to apply a result that belongs to another file or other
/// tracks, and this class cancels the run when the file, the audio or the subtitle change.
final class SubtitleSyncUI: SubtitleSyncObserver, @unchecked Sendable {
    private unowned let controls: ControlsController
    private var sync: SubtitleSync?
    private let lock = NSLock()
    /// The percentage of the run that is going; `nil` without one. Main thread.
    private(set) var progress: UInt8?
    /// The file the run belongs to (a result for another file is dropped).
    private var runPath: String?

    init(controls: ControlsController) { self.controls = controls }

    var isRunning: Bool { progress != nil }

    // MARK: What can be done (main thread)

    /// Whether the subtitle shown can be synchronized now.
    var isAvailable: Bool {
        guard let info = controls.info, controls.hasMedia, !controls.isAudio, !controls.cast.isActive else { return false }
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
            let created = SubtitleSync(player: ffi, ffmpegPath: ffmpeg, cacheDir: nil, observer: self)
            self.sync = created
            return created
        }
        // A choice of the user: automatic translation leaves the subtitles of this file alone from now on.
        controls.speech.userChoseSubtitle()
        beginRun(path: info.path)
        if !sync.start(path: info.path, title: Strings.text(.subtitleSyncTrack)) { clear() }
    }

    /// The run of `path` is under way: the pill shows 0%.
    func beginRun(path: String) {
        runPath = path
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
        // Where the pill is not shown (a small window, an audio file) the words come as a notice.
        if percent == 0 || controls.window.isPip { controls.osd(text) }
    }

    private func clear() {
        progress = nil
        runPath = nil
        controls.syncWorkingText = nil
        controls.updateWorking()
    }

    // MARK: SubtitleSyncObserver (worker thread)

    func progress(percent: UInt8) {
        DispatchQueue.main.async { [self] in
            guard isRunning, controls.info?.path == runPath else { return }
            show(percent)
        }
    }

    func finished(outcome: SubtitleSyncOutcome) {
        DispatchQueue.main.async { [self] in
            guard isRunning, controls.info?.path == runPath else { return }
            clear()
            switch outcome {
            case .done(let shiftMs, let variable, let losesStyling):
                controls.reloadSubtitlePreferences()
                var message = Strings.format(
                    variable ? .subtitleSyncVariable : .subtitleSyncShifted, ["value": DelayFormat.text(Int(shiftMs))])
                if losesStyling { message += "\n" + Strings.text(.subtitleSyncStyleLost) }
                controls.osd(message)
            case .refused(let reason):
                refused(reason)
            }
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
