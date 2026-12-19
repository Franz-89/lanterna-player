import Foundation
import LanternaCore

/// Keeps the list of recent files (the core's `recent.json`) current while files play, and hands the list to the
/// start screen and the File menu. Port of `windows/src/empty_state/recent_ui.rs`.
///
/// Everything here runs on the main thread except the disk work, which goes to one background queue because even
/// normalising a path may touch a network volume. The file being played is saved when it opens (after the first
/// frame), every 30 seconds while it plays, and when it closes.
final class RecentTracker: @unchecked Sendable {
    /// How often the list is saved while a file plays, so a crash does not lose the session.
    static let saveEvery: TimeInterval = 30
    /// The longest a closing app waits for the last save.
    static let quitWait: TimeInterval = 1

    /// The file being watched: where it is now, and how long it is.
    struct Progress: Equatable {
        var path: String
        var position: Double
        var duration: Double
        /// A resume seek is still to be applied: positions below this point are not progress yet.
        var resumeTo: Double?
    }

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
    private var progress: Progress?
    private var lastSave: TimeInterval?
    private var firstTouchPending = false
    private var firstTouchToken = 0
    /// Where a click on "Continue watching" asked the file to start.
    private var manualResume: (path: String, position: Double)?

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
        progress = nil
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

    private func touch(_ progress: Progress) {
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
        record()
        let manual = manualResume.flatMap { $0.path == info.path ? $0.position : nil }
        manualResume = nil
        if info.resumePosition == nil, let manual, manual < info.duration { resume?(manual) }
        guard isEnabled(), !info.path.isEmpty else { return }
        let from = info.resumePosition ?? manual
        progress = Progress(path: info.path, position: from ?? 0, duration: info.duration, resumeTo: from.flatMap { $0 > 0 ? $0 : nil })
        lastSave = Self.now()
        firstTouchPending = true
        firstTouchToken += 1
        let token = firstTouchToken
        // Not before the first frame: start-up does not wait for the list.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
            guard let self, token == firstTouchToken else { return }
            touchFirst()
        }
    }

    private func touchFirst() {
        guard firstTouchPending, let progress else { return }
        firstTouchPending = false
        touch(progress)
    }

    /// The playback state moved on: follow the position of the tracked file and save now and then.
    func stateChanged(_ state: PlaybackState) {
        guard var current = progress, let path = state.path, isTracked(path, current.path) else { return }
        if state.duration > 0 { current.duration = state.duration }
        if state.eofReached {
            current.position = current.duration
            current.resumeTo = nil
        } else if let target = current.resumeTo {
            // The resume seek is not applied yet: keep the saved position until playback passes it.
            if state.position >= target - 2 {
                current.resumeTo = nil
                current.position = state.position
            }
        } else {
            current.position = state.position
        }
        progress = current
        if Self.saveDue(last: lastSave, now: Self.now()), !state.paused, isEnabled() {
            lastSave = Self.now()
            touch(current)
        }
    }

    /// Seconds on a clock that keeps running steadily, unaffected by changes of the date or time zone.
    static func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

    /// Whether the periodic save is due: a file is tracked (`last` set) and `saveEvery` seconds have passed.
    static func saveDue(last: TimeInterval?, now: TimeInterval) -> Bool {
        guard let last else { return false }
        return now - last >= saveEvery
    }

    private var knownPath: (state: String, same: Bool)?

    /// Plain equality first, then the list's own comparison (canonical paths), once per distinct path.
    private func isTracked(_ statePath: String, _ tracked: String) -> Bool {
        if statePath == tracked { return true }
        if let knownPath, knownPath.state == statePath { return knownPath.same }
        let same = sameRecentFile(a: statePath, b: tracked)
        knownPath = (statePath, same)
        return same
    }

    /// The user seeked: from here on the playback position is real progress.
    func userSeeked() { progress?.resumeTo = nil }

    /// Saves the file being watched (it changed, closed or failed).
    func record() {
        firstTouchPending = false
        lastSave = nil
        knownPath = nil
        if isEnabled(), let finished = progress { touch(finished) }
        progress = nil
    }

    /// The tracked file's last position, for a closing app: saved before the process ends.
    func finish(with state: PlaybackState?) {
        if let state { stateChanged(state) }
        guard isEnabled(), let finished = progress else { return }
        progress = nil
        // The app is quitting: this one is written before the process ends, behind what is already queued. The
        // wait is bounded: the queue may be stuck on a network volume that is gone, and quitting must not hang.
        let done = DispatchSemaphore(value: 0)
        queue.async { [self] in
            try? list().touch(path: finished.path, position: finished.position, duration: finished.duration)
            done.signal()
        }
        _ = done.wait(timeout: .now() + Self.quitWait)
    }

    // MARK: "Continue watching"

    /// Opens a row: the file starts where it was left.
    func continueWatching(_ entry: RecentEntry) {
        manualResume = RecentRules.resumePosition(entry).map { (entry.path, $0) }
    }

    func cancelManualResume() { manualResume = nil }
}
