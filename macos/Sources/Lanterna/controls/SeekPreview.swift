import AppKit
import ImageIO
import LanternaCore

/// What the seek tooltip shows for the pointer's position, and where the thumbnails come from.
///
/// The player gets one thumbnail generator (its own libmpv instance, created on the first request and
/// only ever used from the loader's queue); the JPEG files it writes are cached on disk.
final class SeekPreview {
    private let tooltip: SeekTooltipView
    private let loader: ThumbnailLoader<CGImage>
    private var path: String?
    private var duration: Double = 0
    private var chapters: [Chapter] = []
    private var aspect: CGFloat = 16.0 / 9.0
    private var canPreview = false
    /// An address gets thumbnails only when the core says its timeline is finite and not adaptive (see `addressPreview`);
    /// a local file always does.
    private var addressAllowsThumbnails = false

    init(tooltip: SeekTooltipView) {
        self.tooltip = tooltip
        let source = ThumbnailSource()
        sourceBox = source
        loader = ThumbnailLoader(queue: DispatchQueue(label: "lanterna.thumbnails", qos: .userInitiated)) { secs in
            try source.image(at: secs)
        }
        loader.onImage = { [weak self, weak tooltip] image in
            // Thumbnails of a 360 camera file are a piece of the picture in their own shape.
            if image.height > 0 { self?.aspect = CGFloat(image.width) / CGFloat(image.height) }
            tooltip?.setImage(image)
        }
        loader.onUnsupported = { [weak self] in self?.dropThumbnails() }
    }

    private let sourceBox: ThumbnailSource

    /// A new file is loaded (or `nil` when there is none).
    func fileChanged(_ info: MediaInfo?) {
        hide()
        loader.reset()
        tooltip.setImage(nil)
        path = info?.path
        duration = info?.duration ?? 0
        chapters = info?.chapters ?? []
        // Files without seek preview show the time only (no frames to preview).
        canPreview = info.map { mediaProfile(kind: $0.kind, duration: $0.duration, image: $0.image).seekPreview && $0.videoWidth > 0 && $0.videoHeight > 0 } ?? false
        if let info, canPreview { aspectChanged(info) }
        addressAllowsThumbnails = false
        sourceBox.path = path
    }

    /// Whether hovering the seek bar shows pictures of the video.
    var showsThumbnails: Bool { canPreview && (!isAddress || addressAllowsThumbnails) }

    private var isAddress: Bool { path.map(SourceName.isAddress) ?? false }

    /// The player's state says whether the address being played can have previews (its timeline is finite and the
    /// stream is not adaptive). Only for the file this preview was told about.
    func stateChanged(_ state: PlaybackState) {
        guard isAddress, state.path == path else { return }
        addressAllowsThumbnails = state.addressPreview
    }

    /// The picture is shown turned: the thumbnails take its new shape.
    func aspectChanged(_ info: MediaInfo) {
        let size = info.displaySize
        if size.height > 0 { aspect = size.width / size.height }
    }

    /// The pointer is at `fraction` of the seek bar; `anchorX` and `barTop` are in the tooltip's
    /// superview's coordinates.
    func hover(fraction: Double, anchorX: CGFloat, barTop: CGFloat, containerWidth: CGFloat) {
        guard duration > 0, path != nil else { return hide() }
        let secs = min(max(fraction, 0), 1) * duration
        let thumbs = canPreview && !loader.isUnsupported && (!isAddress || addressAllowsThumbnails)
        tooltip.show(
            text: TimeFormat.clock(secs), chapter: ChapterText.tooltipText(at: secs, chapters: chapters),
            withThumb: thumbs, aspect: aspect,
            anchorX: anchorX, barTop: barTop, containerWidth: containerWidth)
        if thumbs { loader.request(seconds: secs) }
    }

    func hide() {
        loader.cancel()
        tooltip.hide()
    }

    private func dropThumbnails() {
        tooltip.setImage(nil)
    }
}

/// Makes thumbnail images with the core's generator. Touched only from the loader's queue, except
/// `path`, which is set on the main thread before a file's first request.
private final class ThumbnailSource: @unchecked Sendable {
    private let lock = NSLock()
    private var _path: String?
    private var generator: ThumbnailGenerator?
    private var generatorFailed = false

    var path: String? {
        get { lock.withLock { _path } }
        set { lock.withLock { _path = newValue } }
    }

    func image(at secs: Double) throws -> CGImage {
        guard let path else { throw ThumbnailFailure.failed }
        if generatorFailed { throw ThumbnailFailure.unsupported }
        if generator == nil {
            do {
                generator = try ThumbnailGenerator(libmpvPath: LibMpv.path, cacheDir: Self.cacheDir.path)
            } catch {
                Log.error("thumbnails unavailable: \(error)")
                generatorFailed = true
                throw ThumbnailFailure.unsupported
            }
        }
        guard let generator else { throw ThumbnailFailure.failed }
        let file: String
        do {
            file = try generator.thumbnailAt(path: path, secs: secs)
        } catch LanternaError.Unsupported {
            throw ThumbnailFailure.unsupported
        } catch {
            throw ThumbnailFailure.failed
        }
        // Decode here, off the main thread, so showing it costs nothing.
        let options = [kCGImageSourceShouldCacheImmediately: true] as CFDictionary
        guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: file) as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(src, 0, options)
        else { throw ThumbnailFailure.failed }
        return image
    }

    static var cacheDir: URL {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        return base.appendingPathComponent("Lanterna/thumbnails", isDirectory: true)
    }
}
