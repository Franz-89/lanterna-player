import Foundation

/// Writes the latest value of something to disk on a background queue, so a change on the main thread does not wait
/// for the file system. Values that arrive while a write is waiting replace it (only the newest is written);
/// `flush()` waits until everything submitted so far is on disk, which the app calls when it ends.
final class LatestWriter<Value: Sendable>: @unchecked Sendable {
    private let queue: DispatchQueue
    private let lock = NSLock()
    private var pending: Value?
    private let write: @Sendable (Value) -> Void

    init(label: String, write: @escaping @Sendable (Value) -> Void) {
        queue = DispatchQueue(label: label, qos: .utility)
        self.write = write
    }

    func submit(_ value: Value) {
        lock.lock()
        let queued = pending != nil
        pending = value
        lock.unlock()
        if !queued { queue.async { [self] in drain() } }
    }

    /// Returns when the newest submitted value has been written.
    func flush() {
        queue.sync { drain() }
    }

    private func drain() {
        lock.lock()
        let value = pending
        pending = nil
        lock.unlock()
        if let value { write(value) }
    }
}
