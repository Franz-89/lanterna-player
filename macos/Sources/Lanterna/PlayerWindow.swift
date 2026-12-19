import AppKit
import LanternaCore

/// The single player window: black, dark, content under a transparent title bar.
final class PlayerWindow: NSWindow {
    private(set) var userResized = false
    private var sizedForVideo = false
    /// The frame from the last launch, when there was a usable one: the video is fitted inside it.
    private var restoredFrame: NSRect?
    /// The frame before native fullscreen took the whole screen: what is remembered when quitting there.
    private var frameBeforeFullScreen: NSRect?
    /// What Picture-in-Picture changed, kept to put back; `nil` when the window is not compact.
    private var pipSaved: PipSaved?
    /// Entering Picture-in-Picture from fullscreen waits for the window to come out of it.
    private var pipAfterFullScreen = false
    /// Where the compact window was last left in this session.
    private var lastPipFrame: NSRect?
    /// Handles keys, scrolling, gestures and clicks on the video.
    var input: InputController?
    /// An audio file is open: the window is the compact music player (see `setAudio`).
    private(set) var isAudio = false
    /// The layout-area width the user chose for the audio window; `nil` until one is remembered or chosen.
    private var audioWidth: CGFloat?
    /// Told when the user resizes the audio window, so the width can be kept for the next launch.
    var onAudioWidthChosen: ((CGFloat) -> Void)?
    /// The video window as it was when the audio window replaced it, to come back to.
    private var videoFrameBeforeAudio: NSRect?
    /// The compact size has not been applied yet (fullscreen or zoomed window): it is, when they end.
    private var audioFitPending = false
    /// The last windowed, unzoomed frame of a video window: what to come back to when audio starts zoomed.
    private var unzoomedFrame: NSRect?
    /// Audio ended while fullscreen or zoomed: the video window's frame is put back when that ends.
    private var videoRestorePending = false
    /// The video that arrived while the window could not be resized (fullscreen, zoomed): fitted when it can.
    private var deferredFit: (size: NSSize, mode: WindowSize)?

    init() {
        let screen = NSScreen.main ?? NSScreen.screens[0]
        let size = Geometry.emptyContentSize(Theme.emptyContentSize, in: screen.visibleFrame.size, fraction: Theme.emptyWindowFraction)
        super.init(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        appearance = NSAppearance(named: .darkAqua)
        titlebarAppearsTransparent = true
        titleVisibility = .hidden
        backgroundColor = Theme.background
        isReleasedWhenClosed = false
        collectionBehavior.insert(.fullScreenPrimary)
        contentMinSize = Theme.minimumContentSize
        title = Strings.appName
        center()
        let minimum = frameRect(forContentRect: NSRect(origin: .zero, size: Theme.minimumContentSize)).size
        if let saved = WindowMemory.loadSavedFrame(),
            let frame = WindowMemory.restoredFrame(saved: saved, screens: NSScreen.screens.map(\.visibleFrame), minimum: minimum) {
            setFrame(frame, display: false)
            restoredFrame = frame
        }
    }

    override var canBecomeKey: Bool { true }

    /// Fixes the window's aspect ratio to the video's and sizes the window for it. With a fixed size
    /// setting (Metà, Originale, Doppia) every video is sized and the window keeps its centre (or is centred
    /// on the screen before any position is known); with Personalizzata only the first video fits ~70 % of the
    /// screen's visible frame, and only if the user has not resized the window. Audio files, zoomed,
    /// fullscreen and compact windows are never resized by this.
    func fit(toVideo size: NSSize, mode: WindowSize, isAudio: Bool) {
        guard size.width > 0, size.height > 0 else { return }
        videoSize = size
        applyAspect()
        if pipSaved != nil {
            // Another file while compact: same width, new shape.
            refitPip()
            return
        }
        if !isAudio, isZoomed || styleMask.contains(.fullScreen) { deferredFit = (size, mode) }
        guard !isAudio, !isZoomed, !styleMask.contains(.fullScreen), let screen = screen ?? NSScreen.main else { return }
        deferredFit = nil
        let area = screen.visibleFrame
        var frame: NSRect
        if let scale = WindowSizing.scale(for: mode) {
            let chrome = frameRect(forContentRect: NSRect(origin: .zero, size: Theme.minimumContentSize)).size
            let extra = NSSize(width: chrome.width - Theme.minimumContentSize.width, height: chrome.height - Theme.minimumContentSize.height)
            let available = NSSize(width: area.width - extra.width, height: area.height - extra.height)
            let content = WindowSizing.contentSize(
                video: size, scale: scale, backing: screen.backingScaleFactor, available: available, minimum: Theme.minimumContentSize)
            let outer = NSSize(width: content.width + extra.width, height: content.height + extra.height)
            // Without a remembered position (first launch) the window opens centred on the screen.
            let center = placed ? NSPoint(x: self.frame.midX, y: self.frame.midY) : NSPoint(x: area.midX, y: area.midY)
            frame = WindowSizing.frame(around: center, outer: outer, in: area)
            sizedForVideo = true
        } else {
            guard !sizedForVideo else { return }
            sizedForVideo = true
            guard !userResized else { return }
            var center = NSPoint(x: area.midX, y: area.midY)
            if let restored = restoredFrame {
                // Same place and size as last time; a video of another shape is fitted inside that size.
                let box = contentRect(forFrameRect: restored).size
                let content = Geometry.fittedContentSize(video: size, in: box, fraction: 1)
                frame = frameRect(forContentRect: NSRect(origin: .zero, size: content))
                center = NSPoint(x: restored.midX, y: restored.midY)
            } else {
                let content = Geometry.fittedContentSize(video: size, in: area.size, fraction: Theme.initialWindowFraction)
                frame = frameRect(forContentRect: NSRect(origin: .zero, size: content))
            }
            frame.origin = NSPoint(x: center.x - frame.width / 2, y: center.y - frame.height / 2)
        }
        guard frame != self.frame else { return }
        setFrame(frame, display: true)
    }

    /// The picture was turned a quarter: the window takes the new shape as when a file opens. With the custom size
    /// setting (which leaves the window alone for a new file) the window keeps its size as far as it can: its content
    /// box is refitted to the new shape around the same centre.
    func fitRotated(toVideo size: NSSize, mode: WindowSize) {
        fit(toVideo: size, mode: mode, isAudio: false)
        guard mode == .custom, !isPip, !isZoomed, !styleMask.contains(.fullScreen), !isAudio,
            let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        let box = contentRect(forFrameRect: frame).size
        let content = Geometry.fittedContentSize(video: size, in: box, fraction: 1)
        let outer = frameRect(forContentRect: NSRect(origin: .zero, size: content)).size
        let target = WindowSizing.frame(around: NSPoint(x: frame.midX, y: frame.midY), outer: outer, in: area)
        if target != frame { setFrame(target, display: true) }
    }

    /// Whether the window already has a position of its own: restored from the last launch, or sized for a video.
    private var placed: Bool { restoredFrame != nil || sizedForVideo }

    private var videoSize: NSSize?
    private var aspectLocked = true

    /// Whether the window keeps the video's aspect ratio. A 360 video does not: its picture is shown
    /// through a perspective view that fills any window shape (Windows only fits the first size).
    func setAspectLocked(_ locked: Bool) {
        aspectLocked = locked
        applyAspect()
    }

    private func applyAspect() {
        if aspectLocked, !isAudio, let videoSize {
            contentAspectRatio = videoSize
        } else {
            // Setting the resize increments replaces any aspect ratio.
            contentResizeIncrements = NSSize(width: 1, height: 1)
        }
    }

    /// Called by the delegate when the user starts dragging a window edge.
    func noteUserResize() { if !isAudio { userResized = true } }

    func noteWillEnterFullScreen() {
        frameBeforeFullScreen = frame
        if isAudio {
            // A maximum height would stop fullscreen: the limits come back when it ends.
            liftAudioSizeLimits()
            audioFitPending = true
        }
    }

    /// What to remember for the next launch: the windowed frame, even when quitting from fullscreen.
    /// `nil` when the audio window is open and no video window came before it: the saved frame stays.
    var rememberedGeometry: WindowGeometry? {
        if isAudio { return videoFrameBeforeAudio.map { WindowMemory.geometry(for: $0, maximized: false) } }
        // Quitting from Picture-in-Picture remembers the window it came from, not the small one.
        let windowed = pipSaved?.frame ?? (styleMask.contains(.fullScreen) ? (frameBeforeFullScreen ?? frame) : frame)
        return WindowMemory.geometry(for: windowed, maximized: isZoomed)
    }

    // MARK: Audio

    /// The height of the title bar over the layout area (the window's content runs under it).
    var titleBarHeight: CGFloat {
        guard let content = contentView else { return 28 }
        return max(content.bounds.height - contentLayoutRect.height, 0)
    }

    /// An audio file opens (or a video, or nothing, takes its place). The audio window is the content area of
    /// 440 × 160 pt below the title bar, with a width the user can change (360 at least) and a fixed height.
    /// It stays where the window is. Not applied while the window is fullscreen or zoomed; the video window's
    /// frame is kept, to come back to it.
    func setAudio(_ on: Bool, rememberedWidth: CGFloat? = nil) {
        guard on != isAudio else { return }
        if on {
            // Leaving Picture-in-Picture without animation: the frame below is then the window's real one.
            if isPip { leavePip(animated: false) }
            if sizedForVideo {
                videoFrameBeforeAudio = AudioGeometry.videoFrameToKeep(
                    current: frame, beforeFullScreen: frameBeforeFullScreen, unzoomed: unzoomedFrame,
                    fullScreen: styleMask.contains(.fullScreen), zoomed: isZoomed, previous: videoFrameBeforeAudio)
            }
            if audioWidth == nil { audioWidth = rememberedWidth }
            isAudio = true
            videoRestorePending = false
            deferredFit = nil
            applyAspect()
            fitToAudio()
        } else {
            isAudio = false
            audioFitPending = false
            liftAudioSizeLimits()
            // The next video is fitted again, inside the window the previous one had.
            restoredFrame = videoFrameBeforeAudio ?? restoredFrame
            sizedForVideo = false
            userResized = false
            videoRestorePending = true
            restoreVideoWindow()
            applyAspect()
        }
    }

    /// The compact size's limits go away (the minimum and maximum content size of the audio window).
    private func liftAudioSizeLimits() {
        contentMinSize = Theme.minimumContentSize
        contentMaxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    }

    /// Puts the window back to the video frame it had (or the empty window's size) once it is neither
    /// fullscreen nor zoomed, then runs the size rule for the video that was waiting.
    private func restoreVideoWindow() {
        guard videoRestorePending, !isAudio, !styleMask.contains(.fullScreen), !isZoomed else { return }
        videoRestorePending = false
        var target = restoredFrame
        if target == nil {
            let size = frameRect(forContentRect: NSRect(origin: .zero, size: Theme.emptyContentSize)).size
            target = NSRect(x: frame.midX - size.width / 2, y: frame.maxY - size.height, width: size.width, height: size.height)
        }
        if let target, target != frame { setFrame(target, display: true) }
        if let deferred = deferredFit { fit(toVideo: deferred.size, mode: deferred.mode, isAudio: false) }
    }

    /// The window moved or changed size: remembers the video window's own frame, and finishes what waited
    /// for zoom to end.
    func noteFrameChanged() {
        if !isAudio, !isPip, !styleMask.contains(.fullScreen), !isZoomed { unzoomedFrame = frame }
        fitToAudioIfPending()
        restoreVideoWindow()
    }

    /// Gives the window the compact size at its current position.
    private func fitToAudio() {
        guard isAudio, !isPip else { return }
        guard !styleMask.contains(.fullScreen), !isZoomed else {
            audioFitPending = true
            return
        }
        audioFitPending = false
        let titleBar = titleBarHeight
        let height = Theme.audioClientH + titleBar
        contentMinSize = NSSize(width: Theme.audioMinW, height: height)
        contentMaxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: height)
        guard let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        let target = AudioGeometry.frame(current: frame, titleBar: titleBar, requestedWidth: audioWidth, area: area)
        if target != frame { setFrame(target, display: true) }
    }

    /// Applies a compact size that had to wait for fullscreen or zoom to end.
    func fitToAudioIfPending() {
        if audioFitPending { fitToAudio() }
    }

    /// The user let go of a window edge: in the audio window that is the width to remember.
    func noteDidEndLiveResize() {
        guard isAudio, let width = AudioGeometry.widthToRemember(
            layoutWidth: contentLayoutRect.width, fullScreen: styleMask.contains(.fullScreen), zoomed: isZoomed)
        else { return }
        audioWidth = width
        onAudioWidthChosen?(width)
    }

    // MARK: Picture-in-Picture

    /// The window as it was before Picture-in-Picture.
    private struct PipSaved {
        var frame: NSRect
        var styleMask: NSWindow.StyleMask
        var level: NSWindow.Level
        var collectionBehavior: NSWindow.CollectionBehavior
        var minSize: NSSize
        var wasFullScreen: Bool
    }

    /// Posted when the window turns compact or comes back.
    static let pipDidChange = Notification.Name("LanternaPipDidChange")

    var isPip: Bool { pipSaved != nil }

    /// Whether Picture-in-Picture can start: there is a picture and a window to take it from.
    var canEnterPip: Bool { videoSize != nil && !isAudio }

    /// The shape of the compact window: the video's, or 16:9 for a 360 video (which fills any shape).
    private var pipAspect: CGFloat {
        guard aspectLocked, let videoSize, videoSize.height > 0 else { return 16.0 / 9.0 }
        return videoSize.width / videoSize.height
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
            minSize: contentMinSize, wasFullScreen: wasFullScreen)
        // No close, minimise or fullscreen: Restore and Close are on the bar. Without them the title bar
        // strip does nothing on a double click.
        styleMask = [.titled, .resizable, .fullSizeContentView]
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
        setFrame(frameRect(forContentRect: target), display: true, animate: true)
        NotificationCenter.default.post(name: Self.pipDidChange, object: self)
    }

    /// Back to the window it came from, at its previous frame, and to fullscreen if it was there.
    func leavePip(animated: Bool = true) {
        guard let saved = pipSaved else { return }
        pipSaved = nil
        lastPipFrame = frame
        styleMask = saved.styleMask
        collectionBehavior = saved.collectionBehavior
        level = saved.level
        for kind in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
            standardWindowButton(kind)?.isHidden = false
        }
        contentMinSize = saved.minSize
        applyAspect()
        setFrame(saved.frame, display: true, animate: animated)
        NotificationCenter.default.post(name: Self.pipDidChange, object: self)
        if saved.wasFullScreen, animated {
            DispatchQueue.main.async { [weak self] in self?.toggleFullScreen(nil) }
        }
    }

    /// Fullscreen has ended: a Picture-in-Picture that was waiting for it starts now.
    func noteDidExitFullScreen() {
        // After the system has put the frame back, not during the transition.
        DispatchQueue.main.async { [weak self] in
            self?.fitToAudioIfPending()
            self?.restoreVideoWindow()
        }
        guard pipAfterFullScreen else { return }
        pipAfterFullScreen = false
        pipReturnsToFullScreen = true
        DispatchQueue.main.async { [weak self] in self?.enterPip() }
    }

    private var pipReturnsToFullScreen = false

    /// The compact window follows a new video shape, keeping its width and its bottom right corner.
    private func refitPip() {
        let aspect = pipAspect
        contentMinSize = PipGeometry.minimumSize(aspect: aspect)
        if aspectLocked { contentAspectRatio = NSSize(width: aspect, height: 1) }
        let area = (screen ?? NSScreen.main ?? NSScreen.screens[0]).visibleFrame
        setFrame(frameRect(forContentRect: PipGeometry.refit(contentRect(forFrameRect: frame), aspect: aspect, in: area)), display: true, animate: true)
    }

    /// Fullscreen is not a thing while compact: the key, the button and the menu bring the window back.
    override func toggleFullScreen(_ sender: Any?) {
        if isPip {
            leavePip()
        } else {
            super.toggleFullScreen(sender)
        }
    }

    // MARK: Input (handled by `InputController`)

    /// Keys come here before the menu bar's shortcuts, so a held arrow repeats and ⇧← is not mistaken for ←.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if let input, input.keyDown(event) { return true }
        return super.performKeyEquivalent(with: event)
    }

    /// Plain letter keys never reach `performKeyEquivalent` (AppKit sends it only keys with ⌘ or ⌃, and
    /// function keys such as the arrows), so they are handled here. Keys nobody wants are dropped silently
    /// (no system beep over a video).
    override func keyDown(with event: NSEvent) {
        _ = input?.keyDown(event)
    }

    override func mouseDown(with event: NSEvent) {
        if let input { input.mouseDown(event) } else { super.mouseDown(with: event) }
    }

    override func rightMouseDown(with event: NSEvent) {
        if let input { input.rightMouseDown(event) } else { super.rightMouseDown(with: event) }
    }

    override func mouseDragged(with event: NSEvent) {
        if let input { input.mouseDragged(event) } else { super.mouseDragged(with: event) }
    }

    override func mouseUp(with event: NSEvent) {
        if let input { input.mouseUp(event) } else { super.mouseUp(with: event) }
    }

    override func scrollWheel(with event: NSEvent) {
        if let input { input.scrollWheel(event) } else { super.scrollWheel(with: event) }
    }

    override func magnify(with event: NSEvent) {
        if let input { input.magnify(event) } else { super.magnify(with: event) }
    }
}
