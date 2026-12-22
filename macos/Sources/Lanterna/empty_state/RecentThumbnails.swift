import Foundation
import ImageIO
import LanternaCore

/// Makes the thumbnails of the "Continue watching" rows with the background generator of `ThumbnailService`. The JPEG
/// files are cached on disk; decoding happens here, off the main thread.
final class RecentThumbnails: @unchecked Sendable {
    private let queue = DispatchQueue(label: "lanterna.recent-thumbnails", qos: .utility)
    private let lock = NSLock()
    private var token = 0

    /// Produces the pictures of `items` one after the other; `done` runs on the main thread for each one.
    func request(_ items: [(path: String, position: Double)], done: @escaping (String, Double, CGImage) -> Void) {
        let mine = lock.withLock {
            token += 1
            return token
        }
        for item in items {
            queue.async { [self] in
                guard lock.withLock({ token == mine }), let image = image(item.path, item.position) else { return }
                guard lock.withLock({ token == mine }) else { return }
                DispatchQueue.main.async { done(item.path, item.position, image) }
            }
        }
    }

    /// Cancels what is queued. The generator is not dropped here: the service releases it when it has been idle.
    func stop() {
        lock.withLock { token += 1 }
    }

    private func image(_ path: String, _ position: Double) -> CGImage? {
        // A file without artwork (a 3D model) is not opened by the thumbnail player.
        if let kind = mediaKindOfPath(path: path),
           mediaProfile(kind: kind, duration: 0, image: nil).artwork == .none { return nil }
        guard let file = try? ThumbnailService.shared.with(.background, { try $0.thumbnailAt(path: path, secs: position) }) else { return nil }
        let options = [kCGImageSourceShouldCacheImmediately: true] as CFDictionary
        guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: file) as CFURL, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, options)
    }
}
