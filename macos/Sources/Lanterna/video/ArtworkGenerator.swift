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

/// The one thumbnail generator behind the Now Playing artwork of a video and the cover of an audio file. It is
/// created on first use and kept, so a track change does not start a libmpv instance each time, and a file
/// that gave no picture is not read again.
final class ArtworkGenerator: @unchecked Sendable {
    static let shared = ArtworkGenerator()

    private let lock = NSLock()
    private var generator: ThumbnailGenerator?
    private var noThumbnail = MissCache()
    private var noCover = MissCache()

    /// The frame file of `path` at `secs`, or `nil` (also for a file that failed before).
    func thumbnail(path: String, secs: Double) -> String? {
        lock.withLock {
            guard !noThumbnail.contains(path), let generator = ready() else { return nil }
            if let file = try? generator.thumbnailAt(path: path, secs: secs) { return file }
            noThumbnail.insert(path)
            return nil
        }
    }

    /// The cover file of `path`, or `nil` when the file has none.
    func cover(path: String) -> String? {
        lock.withLock {
            guard !noCover.contains(path), let generator = ready() else { return nil }
            if let file = try? generator.coverArt(path: path) { return file }
            noCover.insert(path)
            return nil
        }
    }

    private func ready() -> ThumbnailGenerator? {
        if generator == nil {
            generator = try? ThumbnailGenerator(libmpvPath: LibMpv.path, cacheDir: Self.cacheDir.path)
        }
        return generator
    }

    private static var cacheDir: URL {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        return base.appendingPathComponent("Lanterna/thumbnails", isDirectory: true)
    }
}
