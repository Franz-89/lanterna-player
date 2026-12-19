import AppKit
import ImageIO
import LanternaCore

/// Finds the cover of an audio file off the main thread: the picture embedded in the file, else a
/// `cover`, `folder`, `front` or `albumart` image next to it (the core's `ThumbnailGenerator.coverArt`).
/// The shared artwork generator does the work, and remembers files without a cover.
final class CoverArtLoader: @unchecked Sendable {
    /// Largest side of the decoded image: the fullscreen cover on a large retina screen needs about this.
    static let maxPixels = 1600

    private let queue = DispatchQueue(label: "lanterna.cover", qos: .userInitiated)
    private let lock = NSLock()
    private var generation = 0

    /// Looks for the cover of `path`; `completion` runs on the main thread with the image, or `nil` when the
    /// file has none. A newer `load` or a `cancel` drops the answer of an older one.
    func load(path: String, completion: @escaping (CGImage?) -> Void) {
        let mine = lock.withLock {
            generation += 1
            return generation
        }
        queue.async { [self] in
            let image = Self.cover(path: path)
            DispatchQueue.main.async { [self] in
                guard lock.withLock({ generation }) == mine else { return }
                completion(image)
            }
        }
    }

    func cancel() { lock.withLock { generation += 1 } }

    private static func cover(path: String) -> CGImage? {
        guard let file = ArtworkGenerator.shared.cover(path: path) else { return nil }
        return decode(URL(fileURLWithPath: file))
    }

    /// The image, scaled down to `maxPixels` and with its orientation applied.
    static func decode(_ url: URL) -> CGImage? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixels,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }
}
