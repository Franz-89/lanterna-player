import AppKit
import LanternaCore

/// Image mode: the commands behind the bar's zoom, rotate, motion and slideshow buttons, the image keys, the wheel and
/// the menus. Every one of them acts on a flat picture only; the core holds the zoom, pan and slideshow.
extension ControlsController {
    /// The mode the keyboard shortcuts act in for what is open now.
    var keyScope: KeyScope { keyScopeForState(hasMedia: hasMedia, profile: profile) }

    /// A picture is open, flat or shown as a 360 view: the image keys and the slideshow apply. In the 360 view
    /// the zoom and fit keys act on the view instead (`KeyAction.viewInstead`).
    var isImageScope: Bool { keyScope == .image }

    /// A picture is open and flat: zoom and pan act on the picture itself.
    var isFlatPicture: Bool { isImageScope && !look.is360 }

    /// The bar is the picture bar (a 360 picture keeps it, with the zoom and rotation off).
    var hasImageBar: Bool { hasMedia && profile.zoomPan }

    /// The zoom and pan of the picture now.
    var imageViewState: ImageViewState? { isFlatPicture ? player?.currentImageView() : nil }

    /// Whether the picture is zoomed past Fit.
    var imageZoomed: Bool { imageViewState.map { !$0.fit } ?? false }

    /// The slideshow button and key work with a running slideshow, or a folder with more than one file.
    var canSlideshow: Bool { hasMedia && profile.slideshow && (state.slideshow || (folder?.count ?? 0) > 1) }

    /// The zoom button and keys: a flat picture.
    var canZoomImage: Bool { isFlatPicture }

    /// The motion button, key and menu entry: a flat picture that has a clip to play.
    var motionOffered: Bool { isFlatPicture && info?.image?.motion == true }

    // MARK: Zoom

    /// Zooms by `factor` around `point` (physical pixels from the top left of the video), or the middle.
    func zoomImage(by factor: Double, at point: ImagePoint? = nil) {
        guard canZoomImage else { return }
        player?.zoomImage(by: factor, at: point)
        imageViewChanged()
    }

    /// The zoom keys: `steps` presses around the middle.
    func zoomImage(steps: Int) { zoomImage(by: imageKeyZoomFactor(steps: Int32(steps))) }

    func toggleImageActualSize(at point: ImagePoint? = nil) {
        guard canZoomImage else { return }
        player?.toggleImageActualSize(at: point)
        imageViewChanged()
    }

    /// Actual size chosen from a menu: 1:1 whatever the zoom is now (a picture already there stays).
    func setImageActualSize() {
        guard canZoomImage, let view = imageViewState else { return }
        switch imageActualSizeStep(state: view) {
        case .toggle: toggleImageActualSize()
        case .zoom(let factor): zoomImage(by: factor)
        case .keep: break
        }
    }

    func resetImageView() {
        guard canZoomImage else { return }
        player?.resetImageViewNow()
        imageViewChanged()
    }

    /// Moves the picture by a pointer move of `dx`, `dy` physical pixels (down positive).
    func panImage(dx: Double, dy: Double) {
        guard canZoomImage else { return }
        player?.panImage(dx: dx, dy: dy)
    }

    /// The message of the new zoom, and the zoom button follows it.
    private func imageViewChanged() {
        if let view = imageViewState { osd(ImageRules.zoomText(view)) }
        syncBar()
    }

    // MARK: Rotation and slideshow

    /// R / ⇧R and the menus: a quarter turn clockwise (+1) or counterclockwise (−1) from the rotation now.
    func rotateImage(by quarters: Int) {
        guard canRotate else { return }
        rotateVideo(Int(imageRotationAfter(current: UInt32(clamping: rotation), steps: Int32(quarters))))
    }

    func toggleSlideshow() {
        guard canSlideshow else { return }
        player?.setSlideshowRunning(!state.slideshow)
    }

    /// L, the bar's motion button and the menus: plays the clip of the photo in place of the picture, or brings the
    /// picture back. The state report says which happened.
    func toggleMotion() {
        guard motionOffered else { return }
        player?.toggleMotion()
    }

    /// The report that the slideshow started or stopped, as a message.
    func slideshowChanged(running: Bool) {
        osd(Strings.text(running ? .osdSlideshowStarted : .osdSlideshowStopped))
    }
}
