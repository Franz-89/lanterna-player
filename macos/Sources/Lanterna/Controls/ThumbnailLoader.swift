import Foundation

/// Why a thumbnail could not be made.
enum ThumbnailFailure: Error {
    /// The file or the machine cannot produce thumbnails at all: stop asking.
    case unsupported
    /// This one failed (a damaged frame, a busy decoder): later positions may still work.
    case failed
}

/// Fetches the thumbnail for a position, off the main thread.
///
/// A request waits `debounce` (80 ms) so a moving pointer does not queue a thumbnail per pixel; the
/// newest request wins: a request that is superseded before it starts is dropped, and a result that
/// arrives after a newer request (or a `cancel`) is not delivered. `request`, `cancel`, `reset` and the
/// callbacks are all on the main thread; `fetch` runs on `queue`.
final class ThumbnailLoader<Image> {
    var onImage: ((Image) -> Void)?
    /// `fetch` reported `.unsupported`: no more requests are made until `reset`.
    var onUnsupported: (() -> Void)?
    private(set) var isUnsupported = false

    private let debounce: TimeInterval
    private let queue: DispatchQueue
    private let fetch: (Double) throws -> Image
    private let lock = NSLock()
    private var generation = 0
    private var pending: DispatchWorkItem?

    init(debounce: TimeInterval = 0.08, queue: DispatchQueue, fetch: @escaping (Double) throws -> Image) {
        self.debounce = debounce
        self.queue = queue
        self.fetch = fetch
    }

    /// Asks for the thumbnail at `seconds`, replacing any earlier request.
    func request(seconds: Double) {
        guard !isUnsupported else { return }
        let id = bump()
        pending?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.start(seconds, id) }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + debounce, execute: work)
    }

    /// Drops the pending and the running request (the pointer left the bar).
    func cancel() {
        pending?.cancel()
        pending = nil
        _ = bump()
    }

    /// Forgets that thumbnails were unsupported (a new file).
    func reset() {
        cancel()
        isUnsupported = false
    }

    private func bump() -> Int {
        lock.withLock {
            generation += 1
            return generation
        }
    }

    private func isCurrent(_ id: Int) -> Bool { lock.withLock { generation == id } }

    private func start(_ seconds: Double, _ id: Int) {
        guard isCurrent(id) else { return }
        queue.async { [self] in
            guard isCurrent(id) else { return }
            let result = Result { try fetch(seconds) }
            DispatchQueue.main.async { [self] in
                guard isCurrent(id) else { return }
                switch result {
                case .success(let image): onImage?(image)
                case .failure(ThumbnailFailure.unsupported):
                    isUnsupported = true
                    onUnsupported?()
                case .failure: break
                }
            }
        }
    }
}
