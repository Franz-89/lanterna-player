import AppKit
import LanternaCore

extension PlayerWindow {
    // MARK: Picture-in-Picture

    /// The window as it was before Picture-in-Picture.
    struct PipSaved {
        var frame: NSRect
        var styleMask: NSWindow.StyleMask
        var level: NSWindow.Level
        var collectionBehavior: NSWindow.CollectionBehavior
        var wasFullScreen: Bool
    }

    /// Posted when the window turns compact or comes back.
    static let pipDidChange = Notification.Name("LanternaPipDidChange")

    var isPip: Bool { pipSaved != nil }

    /// Whether Picture-in-Picture can start: the open file offers it (its profile's `pip`) and there is a picture
    /// and a window to take it from.
    var canEnterPip: Bool { videoSize != nil && pipAllowed }

    /// The shape of the compact window: the aspect forced from the menu, else the video's; 16:9 for a 360 video (which
    /// fills any shape).
    private var pipAspect: CGFloat {
        PipGeometry.aspect(forced: forcedAspect, locked: aspectLocked, video: videoSize)
    }

    func togglePip() {
        if isPip { leavePip() } else { enterPip() }
    }

    /// The same window, made small: no title bar buttons, above other windows, on every Space and over
    /// fullscreen apps, in a corner of the screen. The video layer, the renderer and the controls stay where
    /// they are, so nothing is drawn twice.
    func enterPip() {
        guard isPip == false, canEnterPip else { return }
        if styleMask.contains(.fullScreen) {
            pipAfterFullScreen = true
            toggleFullScreen(nil)
            return
        }
        let wasFullScreen = pipReturnsToFullScreen
        pipReturnsToFullScreen = false
        pipSaved = PipSaved(
            frame: frame, styleMask: styleMask, level: level, collectionBehavior: collectionBehavior,
            wasFullScreen: wasFullScreen)
        // No close, minimise or fullscreen: Restore and Close are on the bar. Without them the title bar
        // strip does nothing on a double click.
        sizeByApp { styleMask = [.titled, .resizable, .fullSizeContentView] }
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .fullScreenDisallowsTiling]
        level = .floating
        for kind in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
            standardWindowButton(kind)?.isHidden = true
        }
        let aspect = pipAspect
        let minimum = PipGeometry.minimumSize(aspect: aspect)
        contentMinSize = minimum
        if aspectLocked { contentAspectRatio = NSSize(width: aspect, height: 1) }
        let area = (screen ?? NSScreen.main ?? NSScreen.screens[0]).visibleFrame
        let target = PipGeometry.reopenFrame(
            last: lastPipFrame, aspect: aspect, screens: NSScreen.screens.map(\.visibleFrame), fallback: area)
        sizeByApp { setFrame(frameRect(forContentRect: target), display: true, animate: true) }
        NotificationCenter.default.post(name: Self.pipDidChange, object: self)
    }

    /// Back to the window it came from, at its previous frame, and to fullscreen if it was there.
    func leavePip(animated: Bool = true) {
        guard let saved = pipSaved else { return }
        pipSaved = nil
        lastPipFrame = frame
        sizeByApp { styleMask = saved.styleMask }
        collectionBehavior = saved.collectionBehavior
        level = saved.level
        for kind in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
            standardWindowButton(kind)?.isHidden = false
        }
        contentMinSize = minimumSize
        applyAspect()
        sizeByApp { setFrame(saved.frame, display: true, animate: animated && deferredFit == nil) }
        // Leaving counts as the user's doing, as on Windows; a fit that was already waiting still runs.
        noteUserResize()
        // A video that arrived meanwhile sizes the normal window now (fullscreen comes back after it).
        runDeferredFit()
        NotificationCenter.default.post(name: Self.pipDidChange, object: self)
        if saved.wasFullScreen, animated {
            DispatchQueue.main.async { [weak self] in self?.toggleFullScreen(nil) }
        }
    }

    /// Fullscreen has ended: a Picture-in-Picture that was waiting for it starts now.
    func noteDidExitFullScreen() {
        leavingFullScreen = false
        // After the system has put the frame back, not during the transition.
        DispatchQueue.main.async { [weak self] in
            self?.fitToAudioIfPending()
            self?.restoreVideoWindow()
            self?.runDeferredFit()
        }
        guard pipAfterFullScreen else { return }
        pipAfterFullScreen = false
        pipReturnsToFullScreen = true
        DispatchQueue.main.async { [weak self] in self?.enterPip() }
    }

    /// The compact window follows a new video shape, keeping its width and its bottom right corner.
    func refitPip() {
        let aspect = pipAspect
        contentMinSize = PipGeometry.minimumSize(aspect: aspect)
        if aspectLocked { contentAspectRatio = NSSize(width: aspect, height: 1) }
        let area = (screen ?? NSScreen.main ?? NSScreen.screens[0]).visibleFrame
        let target = PipGeometry.refit(contentRect(forFrameRect: frame), aspect: aspect, in: area)
        sizeByApp { setFrame(frameRect(forContentRect: target), display: true, animate: true) }
    }

    /// Fullscreen is not a thing while compact: the key, the button and the menu bring the window back.
    override func toggleFullScreen(_ sender: Any?) {
        if isPip {
            leavePip()
        } else {
            super.toggleFullScreen(sender)
        }
    }
}
