import Foundation
import LanternaCore

/// Keeps the list of recent files (the core's `recent.json`) current while files play, and hands the list to the
/// start screen and the File menu. What to save and when (the 30-second save, the resume rules, pictures leaving
/// no trace) is decided by the core's tracker (`RecentTracking`); this class owns the threads, the timers and the UI.
///
/// Everything here runs on the main thread except the disk work, which goes to one background queue because even
/// normalising a path may touch a network volume. The file being played is saved when it opens (after the first
/// frame), every 30 seconds while it plays, and when it closes.
final class RecentTracker: @unchecked Sendable {
    /// The longest a closing app waits for the last save.
    static let quitWait: TimeInterval = 1

    private let dataDir: String
    private let queue = DispatchQueue(label: "lanterna.recent", qos: .utility)
    private var history: RecentHistory?
    /// Newest first, as last read from the disk.
    private(set) var entries: [RecentEntry] = []
    /// Called on the main thread when `entries` changed.
    var onChange: (() -> Void)?
    /// Whether the setting that keeps the list is on.
    var isEnabled: () -> Bool = { true }
    /// Seeks the player (a "Continue watching" start) and shows the resume message.
    var resume: ((Double) -> Void)?

    private var generation = 0
    private let tracking = RecentTracking()
    /// The new file waits here for its first save, which comes after the first frame.
    private var firstTouch: RecentProgress?
    private var firstTouchToken = 0

    init(dataDir: String) { self.dataDir = dataDir }

    // MARK: The list

    /// Reads the list again (files that disappeared leave it).
    func refresh() {
        guard isEnabled() else { return }
        let generation = generation
        queue.async { [self] in
            let list = self.list().entries()
            DispatchQueue.main.async { self.apply(list, generation: generation) }
        }
    }

    /// Forgets every file.
    func clear() {
        generation += 1
        firstTouch = nil
        _ = tracking.finish()
        apply([], generation: generation)
        queue.async { [self] in
            do { try list().clear() } catch { Log.error("cannot clear the recent files: \(error)") }
        }
    }

    private func list() -> RecentHistory {
        if let history { return history }
        let created = RecentHistory(dataDir: dataDir)
        history = created
        return created
    }

    private func apply(_ new: [RecentEntry], generation: Int) {
        guard generation == self.generation, new != entries else { return }
        entries = isEnabled() ? new : []
        onChange?()
    }

    private func touch(_ progress: RecentProgress) {
        let generation = generation
        queue.async { [self] in
            let history = list()
            do {
                try history.touch(path: progress.path, position: progress.position, duration: progress.duration)
            } catch {
                Log.error("cannot save the recent files: \(error)")
            }
            let list = history.entries()
            DispatchQueue.main.async { self.apply(list, generation: generation) }
        }
    }

    // MARK: The file being played

    /// A file finished loading. `resumePosition` is where the core resumed it from, if it did.
    func fileLoaded(_ info: MediaInfo) {
        let enabled = isEnabled()
        let loaded = tracking.loaded(
            path: info.path, kind: info.kind, duration: info.duration, resumePosition: info.resumePosition,
            remember: enabled, now: Self.now())
        firstTouch = nil
        firstTouchToken += 1
        if enabled, let previous = loaded.previous { touch(previous) }
        if let seek = loaded.seekTo { resume?(seek) }
        guard enabled, let current = loaded.current else { return }
        firstTouch = current
        let token = firstTouchToken
        // Not before the first frame: start-up does not wait for the list.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
            guard let self, token == firstTouchToken else { return }
            touchFirst()
        }
    }

    private func touchFirst() {
        guard let first = firstTouch else { return }
        firstTouch = nil
        touch(first)
    }

    /// The playback state moved on: follow the position of the tracked file and save now and then.
    func stateChanged(_ state: PlaybackState) {
        guard let due = tracking.track(state: state, now: Self.now()), isEnabled() else { return }
        touch(due)
    }

    /// Seconds on a clock that keeps running steadily, unaffected by changes of the date or time zone.
    static func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

    /// The user seeked: from here on the playback position is real progress.
    func userSeeked() { tracking.userSeeked() }

    /// Saves the file being watched (it changed, closed or failed).
    func record() {
        firstTouch = nil
        firstTouchToken += 1
        if let finished = tracking.finish(), isEnabled() { touch(finished) }
    }

    /// The tracked file's last position, for a closing app: saved before the process ends.
    func finish(with state: PlaybackState?) {
        if let state { stateChanged(state) }
        firstTouch = nil
        guard let finished = tracking.finish(), isEnabled() else { return }
        writeAndWait(finished)
    }

    /// The tracked file's position, for a computer about to go down: saved now, and the file stays tracked.
    func saveNow(with state: PlaybackState?) {
        if let state { stateChanged(state) }
        guard let current = tracking.current(), isEnabled() else { return }
        writeAndWait(current)
    }

    /// Written before the process ends, behind what is already queued. The wait is bounded: the queue may be
    /// stuck on a network volume that is gone, and quitting must not hang.
    private func writeAndWait(_ progress: RecentProgress) {
        let done = DispatchSemaphore(value: 0)
        queue.async { [self] in
            try? list().touch(path: progress.path, position: progress.position, duration: progress.duration)
            done.signal()
        }
        _ = done.wait(timeout: .now() + Self.quitWait)
    }

    // MARK: "Continue watching"

    /// Opens a row: the file starts where it was left.
    func continueWatching(_ entry: RecentEntry) {
        if let position = RecentRules.resumePosition(entry) {
            tracking.continueFrom(path: entry.path, position: position)
        } else {
            tracking.cancelContinue()
        }
    }

    func cancelManualResume() { tracking.cancelContinue() }
}
