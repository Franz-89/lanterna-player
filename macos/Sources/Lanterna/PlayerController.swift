import Foundation
import LanternaCore

/// Owns the FFI player and turns its event-thread callbacks into main-thread updates.
/// State updates are coalesced: at most one delivery is pending, and it carries the latest state.
final class PlayerController: PlayerListener, @unchecked Sendable {
    /// All delivered on the main thread.
    /// Setting it delivers a file that finished loading before the handler existed (the player starts
    /// before the window does).
    var onFileLoaded: ((MediaInfo) -> Void)? {
        didSet {
            guard let handler = onFileLoaded, let info = lock.withLock({ missedFileInfo }) else { return }
            lock.withLock { missedFileInfo = nil }
            handler(info)
        }
    }
    var onState: ((PlaybackState) -> Void)?
    var onEndOfFile: ((EndReason) -> Void)?
    var onError: ((String) -> Void)?

    private(set) var player: Player?
    private(set) var settings: Settings?
    private let lock = NSLock()
    private var pendingState: PlaybackState?
    private var deliveryScheduled = false
    private var missedFileInfo: MediaInfo?

    /// Creates the player in render-API mode. Throws when libmpv or the data folder cannot be used.
    init() throws {
        let dirs = defaultDirs()
        let loaded = try loadSettings(dir: dirs.configDir)
        settings = loaded
        player = try Player(
            libmpvPath: LibMpv.path, dataDir: dirs.dataDir, renderApi: true,
            mpvOptions: [], settings: loaded, listener: self)
    }

    func open(_ path: String) throws {
        try player?.open(path: path)
    }

    /// Saves the position and stops the player. Detach the renderer first (see `VideoView.detach`).
    func shutdown() {
        player?.shutdown()
        player = nil
    }

    // MARK: PlayerListener (event thread)

    func onStateChanged(state: PlaybackState) {
        let schedule = lock.withLock {
            pendingState = state
            defer { deliveryScheduled = true }
            return !deliveryScheduled
        }
        guard schedule else { return }
        DispatchQueue.main.async { [self] in
            let latest = lock.withLock {
                deliveryScheduled = false
                defer { pendingState = nil }
                return pendingState
            }
            if let latest { onState?(latest) }
        }
    }

    func onFileLoaded(info: MediaInfo) {
        Timing.markLoaded()
        Timing.mark("fileLoaded")
        DispatchQueue.main.async { [self] in
            if let handler = onFileLoaded {
                handler(info)
            } else {
                lock.withLock { missedFileInfo = info }
            }
        }
    }

    func onEndOfFile(reason: EndReason) {
        DispatchQueue.main.async { [self] in onEndOfFile?(reason) }
    }

    func onError(message: String) {
        DispatchQueue.main.async { [self] in onError?(message) }
    }

    func onPlaybackRestarted() {}
}
