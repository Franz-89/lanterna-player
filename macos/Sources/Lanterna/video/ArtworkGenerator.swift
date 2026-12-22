import Foundation
import LanternaCore

/// Files that gave no picture, remembered for the session so they are not read again; the oldest are forgotten
/// first once `limit` files are held.
struct MissCache {
    let limit: Int
    private var order: [String] = []
    private var set: Set<String> = []

    init(limit: Int = 256) { self.limit = limit }

    func contains(_ key: String) -> Bool { set.contains(key) }

    mutating func insert(_ key: String) {
        guard set.insert(key).inserted else { return }
        order.append(key)
        if order.count > limit { set.remove(order.removeFirst()) }
    }
}

/// The Now Playing artwork of a video and the cover of an audio file, made with the background generator of
/// `ThumbnailService`. A file that gave no picture is not read again.
final class ArtworkGenerator: @unchecked Sendable {
    static let shared = ArtworkGenerator()

    private let lock = NSLock()
    private var noThumbnail = MissCache()
    private var noCover = MissCache()

    /// The frame file of `path` at `secs`, or `nil` (also for a file that failed before).
    func thumbnail(path: String, secs: Double) -> String? {
        lock.withLock {
            guard !noThumbnail.contains(path) else { return nil }
            do { return try ThumbnailService.shared.with(.background) { try $0.thumbnailAt(path: path, secs: secs) } } catch is ThumbnailService.Unavailable {
                return nil   // the service is closed or has no libmpv: not a fact about this file
            } catch {
                noThumbnail.insert(path)
                return nil
            }
        }
    }

    /// The cover file of `path`, or `nil` when the file has none.
    func cover(path: String) -> String? {
        lock.withLock {
            guard !noCover.contains(path) else { return nil }
            do {
                if let file = try ThumbnailService.shared.with(.background, { try $0.coverArt(path: path) }) { return file }
            } catch is ThumbnailService.Unavailable {
                return nil
            } catch {}
            noCover.insert(path)
            return nil
        }
    }
}
