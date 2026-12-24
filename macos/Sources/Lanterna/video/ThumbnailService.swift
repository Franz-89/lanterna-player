import Foundation
import LanternaCore

/// The core's thumbnail generators of the app. Each one is a headless libmpv with its own thread, so there are only
/// two, one per kind of use:
/// - `seekPreview` serves the preview over the seek bar. It stays up for the run: a hover must not wait for a libmpv
///   instance to start, nor behind a slower job of another part of the app.
/// - `background` serves everything else (the Now Playing artwork and covers, the picture of the phone remote, the
///   "Continue watching" rows). It is created on first use and shut down again after a quiet spell, so that a
///   session that stopped asking carries no extra instance.
/// Both use one cache folder, and both are shut down when the app quits.
final class ThumbnailService: @unchecked Sendable {
    enum Lane { case seekPreview, background }

    struct Unavailable: Error {}

    static let shared = ThumbnailService()

    /// How long the background generator stays up without a request.
    static let idleLifetime: TimeInterval = 30

    static var cacheDir: URL {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        return base.appendingPathComponent("Lanterna/thumbnails", isDirectory: true)
    }

    private final class Slot {
        let lock = NSLock()
        var generator: ThumbnailGenerator?
        var failed = false
        /// The generator is up but its mpv cannot make frames (no image output): pictures of models still work.
        var framesDown = false
        var lastUse = Date.distantPast
    }

    private let slots: [Lane: Slot] = [.seekPreview: Slot(), .background: Slot()]
    private let idleQueue = DispatchQueue(label: "lanterna.thumbnail-idle", qos: .utility)

    /// Runs `body` with the generator of `lane`, creating it when needed. Calls on one lane run one at a time, as the
    /// generator's own worker thread would serialise them anyway. Throws `Unavailable` when libmpv cannot make one.
    func with<T>(_ lane: Lane, _ body: (ThumbnailGenerator) throws -> T) throws -> T {
        let slot = slots[lane]!
        slot.lock.lock()
        defer { slot.lock.unlock() }
        guard !isClosed, !slot.failed else { throw Unavailable() }
        let generator: ThumbnailGenerator
        if let current = slot.generator {
            generator = current
        } else {
            do {
                generator = try ThumbnailGenerator(libmpvPath: LibMpv.path, cacheDir: Self.cacheDir.path)
            } catch {
                Log.error("thumbnails unavailable: \(error)")
                slot.failed = true
                throw Unavailable()
            }
            slot.generator = generator
        }
        slot.lastUse = Date()
        defer {
            slot.lastUse = Date()
            if generator.unavailable() { slot.framesDown = true }
            if lane == .background { scheduleRelease(slot) }
        }
        return try body(generator)
    }

    /// Whether frames of videos cannot be made on `lane` (libmpv without the image output): a caller that asks for a
    /// frame can stop offering it. Model stills and covers still go through `with`.
    func framesUnavailable(_ lane: Lane) -> Bool {
        let slot = slots[lane]!
        return slot.lock.withLock { slot.framesDown }
    }

    private func scheduleRelease(_ slot: Slot) {
        idleQueue.asyncAfter(deadline: .now() + Self.idleLifetime + 1) {
            slot.lock.withLock {
                guard let generator = slot.generator, Date().timeIntervalSince(slot.lastUse) >= Self.idleLifetime else { return }
                generator.shutdown()
                slot.generator = nil
            }
        }
    }

    /// Stops both generators for good (the app is quitting). It does not wait for a thumbnail being made: the generators
    /// are shut down on another queue once their current job is over, and the process may end before.
    func shutdown() {
        closedLock.withLock { closed = true }
        for slot in slots.values {
            DispatchQueue.global(qos: .utility).async {
                slot.lock.withLock {
                    slot.generator?.shutdown()
                    slot.generator = nil
                }
            }
        }
    }

    private let closedLock = NSLock()
    private var closed = false

    /// Whether the service was shut down (the app is quitting).
    var isClosed: Bool { closedLock.withLock { closed } }
}
