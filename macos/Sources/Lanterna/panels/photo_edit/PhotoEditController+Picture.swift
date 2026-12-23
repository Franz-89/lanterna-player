import AppKit
import LanternaCore

/// The picture beside the panel: the room it has in the window, and where it lies for the crop frame.
extension PhotoEditController {
    /// How long after a change the place of the picture is read again, and how often: the player reports the size of
    /// its surface, the zoom and the crop tool a few frames later.
    private static let follow: TimeInterval = 0.6
    private static let followEvery: TimeInterval = 0.03

    /// Gives the picture what the panel leaves of the window: the crop frame would lie under the panel otherwise.
    func placePicture() {
        guard let picture = controls.pictureView, let room = picture.superview?.bounds else { return }
        let width = isOpen ? PhotoEditGeometry.pictureWidth(windowWidth: room.width) : room.width
        let frame = CGRect(x: room.minX, y: room.minY, width: width, height: room.height)
        if picture.frame != frame { picture.frame = frame }
        crop?.frame = frame
    }

    /// The editor closed: the picture has the whole window again, and nothing lies on it.
    func dropPicture() {
        following?.invalidate()
        following = nil
        crop?.removeFromSuperview()
        crop = nil
        placePicture()
    }

    /// The picture moves on screen: its place is read now, and again until the player has followed.
    func followPicture() {
        guard isOpen, shown?.needsPicture == true else { return }
        startFollowing()
        readPicture()
    }

    func startFollowing() {
        followUntil = Date().addingTimeInterval(Self.follow)
        guard following == nil else { return }
        let timer = Timer(timeInterval: Self.followEvery, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.followTick() }
        }
        RunLoop.main.add(timer, forMode: .common)
        following = timer
    }

    private func followTick() {
        let wanted = shown?.needsPicture == true
        if wanted { readPicture() }
        if !wanted || Date() >= followUntil {
            following?.invalidate()
            following = nil
        }
    }

    private func readPicture() {
        guard let editor else { return }
        editor.followPicture(scale: Double(controls.window.backingScaleFactor))
        let now = editor.view()
        // Most of the readings find the picture where it was.
        if now != shown { show(now) }
    }

    /// Puts the crop frame on the picture, under the controls, or takes it away.
    func showCrop(_ now: EditorView) {
        guard let frame = now.crop else {
            crop?.removeFromSuperview()
            crop = nil
            return
        }
        if let crop { return crop.show(frame, focusVisible: now.focusVisible) }
        guard let picture = controls.pictureView, let host = picture.superview else { return }
        let view = CropFrameView(frame: picture.frame, crop: frame, focusVisible: now.focusVisible)
        view.onFocus = { [weak self] in
            guard let self, let id = shown?.crop?.id else { return }
            _ = focus(part: id)
        }
        host.addSubview(view, positioned: .below, relativeTo: controls.view)
        crop = view
        NSAccessibility.post(element: view, notification: .layoutChanged)
    }
}
