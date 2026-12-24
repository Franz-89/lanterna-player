import Foundation
import LanternaCore

/// Zoom, pan, slideshow and motion of a picture. The calls only store or read a value under a lock in the core, so they are
/// cheap enough to make from the main thread while the pointer moves, as the 360 view calls are.
extension PlayerController {
    /// The zoom and pan the core has now; `nil` for anything but a flat picture.
    func currentImageView() -> ImageViewState? { player?.imageView() }

    func zoomImage(by factor: Double, at point: ImagePoint?) {
        do { try player?.zoomImage(factor: factor, cursor: point) } catch { Log.error("zoom image: \(error)") }
    }

    func panImage(dx: Double, dy: Double) {
        do { try player?.panImage(dx: dx, dy: dy) } catch { Log.error("pan image: \(error)") }
    }

    func toggleImageActualSize(at point: ImagePoint?) {
        do { try player?.toggleImageActualSize(cursor: point) } catch { Log.error("image actual size: \(error)") }
    }

    func resetImageViewNow() {
        do { try player?.resetImageView() } catch { Log.error("reset image view: \(error)") }
    }

    /// Starts or stops the slideshow; the state report says which happened.
    func setSlideshowRunning(_ on: Bool) {
        run("slideshow") { _ = try $0.setSlideshow(on: on) }
    }

    /// Plays the clip of a motion photo, or stops it; the state report says which happened.
    func toggleMotion() {
        run("motion") { _ = try $0.toggleMotion() }
    }
}
