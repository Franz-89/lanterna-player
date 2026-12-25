import AppKit
import LanternaCore

/// A fit that waits for a window that can be resized. `forced`: the file came after the compact audio window.
struct DeferredFit {
    var size: NSSize
    var mode: WindowSize
    var forced = false
}

/// The single player window: black, dark, content under a transparent title bar.
final class PlayerWindow: NSWindow {
    var userResized = false
    var sizedForVideo = false
    /// The frame from the last launch, when there was a usable one: the video is fitted inside it.
    var restoredFrame: NSRect?
    /// That frame comes from an earlier run: it counts as a shape the user gave the window.
    var restoredFromLastRun = false
    /// The app is changing the frame itself: what changes meanwhile is not the user's doing.
    private var appIsSizing = false
    /// The size and the screens at the last change of the frame.
    private var knownSize = NSSize.zero
    private var knownScreens: [NSRect] = []
    /// The frame before native fullscreen took the whole screen: what is remembered when quitting there.
    var frameBeforeFullScreen: NSRect?
    /// What Picture-in-Picture changed, kept to put back; `nil` when the window is not compact.
    var pipSaved: PipSaved?
    /// Entering Picture-in-Picture from fullscreen waits for the window to come out of it.
    var pipAfterFullScreen = false
    /// Where the compact window was last left in this session.
    var lastPipFrame: NSRect?
    /// Handles keys, scrolling, gestures and clicks on the video.
    var input: InputController?
    /// The layout the open file asks for (its profile's `layout`): `.compact` is the small music window (see
    /// `setLayout`).
    var windowLayout = WindowLayout.full
    /// The open file offers Picture-in-Picture (its profile's `pip`); set when a file loads.
    var pipAllowed = true
    /// The layout-area width the user chose for the audio window; `nil` until one is remembered or chosen.
    var audioWidth: CGFloat?
    /// Told when the user resizes the audio window, so the width can be kept for the next launch.
    var onAudioWidthChosen: ((CGFloat) -> Void)?
    /// The wanted height of the panel under the compact player; `nil` while it is closed.
    var audioPanel: CGFloat?
    /// The height the panel had the last time, for it to open with.
    var rememberedPanelHeight: (() -> CGFloat?)?
    /// Told when the panel opens or closes.
    var onAudioPanelChanged: (() -> Void)?
    /// Told when the user drags the panel to another height, so it can be kept for the next launch.
    var onAudioPanelChosen: ((CGFloat) -> Void)?
    /// The layout area's height when the user took an edge of the window.
    var heightAtResizeStart: CGFloat?
    /// The panel opened or closed and the window has not taken the height for it yet (fullscreen).
    var audioPanelPending = false
    /// The video window as it was when the audio window replaced it, to come back to.
    var videoFrameBeforeAudio: NSRect?
    /// The compact size has not been applied yet (fullscreen or zoomed window): it is, when they end.
    var audioFitPending = false
    /// The last windowed, unzoomed frame of a video window: what to come back to when audio starts zoomed.
    var unzoomedFrame: NSRect?
    /// Audio ended while fullscreen or zoomed: the video window's frame is put back when that ends.
    var videoRestorePending = false
    /// The video that arrived while the window could not be resized (fullscreen, zoomed, compact): fitted when it can.
    var deferredFit: DeferredFit?
    /// Fullscreen is ending: the window is still animating back to its frame.
    var leavingFullScreen = false

    init() {
        let screen = NSScreen.main ?? NSScreen.screens[0]
        let size = WindowSizing.fitted(video: Theme.emptyContentSize, in: screen.visibleFrame.size, fraction: Theme.emptyWindowFraction, enlarge: false)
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
        contentMinSize = minimumSize
        title = Strings.appName
        center()
        let minimum = frameRect(forContentRect: NSRect(origin: .zero, size: Theme.minimumContentSize)).size
        if let saved = WindowMemory.loadSavedFrame(),
            let frame = WindowMemory.restoredFrame(saved: saved, screens: NSScreen.screens.map(\.visibleFrame), minimum: minimum) {
            sizeByApp { setFrame(frame, display: false) }
            // The place of the next video, also when the start screen needs a larger window until then.
            restoredFrame = frame
            restoredFromLastRun = true
            growForStart()
        }
        knownSize = self.frame.size
        knownScreens = NSScreen.screens.map(\.frame)
    }

    /// The start screen is in the window, not a file. The window then has room for its button.
    var showsStart = true {
        didSet {
            guard oldValue != showsStart, pipSaved == nil, windowLayout != .compact else { return }
            contentMinSize = minimumSize
            growForStart()
        }
    }

    /// The smallest content for what the window shows, outside the compact audio window and Picture-in-Picture.
    var minimumSize: NSSize { showsStart ? Theme.minimumStartSize : Theme.minimumContentSize }

    /// Enlarges a window too small for the start screen, around its centre.
    private func growForStart() {
        guard showsStart, !styleMask.contains(.fullScreen), !isZoomed else { return }
        let content = contentRect(forFrameRect: frame).size
        let wanted = NSSize(width: max(content.width, minimumSize.width), height: max(content.height, minimumSize.height))
        guard wanted != content, let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        // The shape of the last video no longer counts.
        contentResizeIncrements = NSSize(width: 1, height: 1)
        let outer = frameRect(forContentRect: NSRect(origin: .zero, size: wanted)).size
        sizeByApp { setFrame(WindowSizing.frame(around: NSPoint(x: frame.midX, y: frame.midY), outer: outer, in: area), display: true) }
    }

    override var canBecomeKey: Bool { true }

    /// Every change of the frame the app makes goes through here.
    func sizeByApp(_ change: () -> Void) {
        let outer = appIsSizing
        appIsSizing = true
        change()
        appIsSizing = outer
        knownSize = frame.size
    }

    /// The green button and the title bar's double click: AppKit's own sizing, in both directions.
    override func zoom(_ sender: Any?) { sizeByApp { super.zoom(sender) } }

    /// The frame changed. A new size the app did not ask for comes from a window manager or the system's tiling: the
    /// user shaped the window. A change of the screens resizes windows by itself and says nothing about the user.
    func noteSizeChange() {
        let screens = NSScreen.screens.map(\.frame)
        if !appIsSizing, frame.size != knownSize, screens == knownScreens, !isPip, !leavingFullScreen,
            !styleMask.contains(.fullScreen), !isZoomed {
            noteUserShape()
        }
        knownSize = frame.size
        knownScreens = screens
    }

    /// The user moved the window by hand.
    func noteUserMove() { if !appIsSizing { noteUserShape() } }

    /// The window is as the user wants it: "Custom" leaves it alone. The compact audio window says nothing about the
    /// video one.
    private func noteUserShape() { if windowLayout != .compact { userResized = true } }

    /// Fixes the window's aspect ratio to the video's and sizes the window for it. With a fixed size
    /// setting (Metà, Originale, Doppia) every video is sized and the window keeps its centre (or is centred
    /// on the screen before any position is known); with Personalizzata each video fits ~70 % of the screen's visible
    /// frame around the window's centre until the user has shaped the window. A frame restored from an earlier run is
    /// such a shape: only the first video is fitted, inside it. A file that follows the compact window is always sized,
    /// as that window was not the user's shape. Zoomed and fullscreen windows are not resized by this:
    /// the fit waits for them. The caller does not ask while the layout is compact.
    func fit(toVideo size: NSSize, mode: WindowSize, afterCompact: Bool = false, approved: Bool = false) {
        guard size.width > 0, size.height > 0 else { return }
        videoSize = size
        applyAspect()
        let forced = afterCompact || deferredFit?.forced == true
        let shaped = userResized || (restoredFromLastRun && sizedForVideo)
        let due = WindowSizing.scale(for: mode) != nil || forced || approved || !shaped
        let waiting = due ? DeferredFit(size: size, mode: mode, forced: forced) : nil
        if pipSaved != nil {
            // Another file while compact: same width, new shape; the normal window is sized when it is back.
            deferredFit = waiting
            refitPip()
            return
        }
        if isZoomed || styleMask.contains(.fullScreen) { deferredFit = waiting }
        guard !isZoomed, !styleMask.contains(.fullScreen), let screen = screen ?? NSScreen.main else { return }
        deferredFit = nil
        guard due else {
            sizedForVideo = true
            return
        }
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
            // The first video may have the frame to go back to; later ones keep the centre the window has now.
            let box = sizedForVideo ? nil : restoredFrame
            var center = placed ? NSPoint(x: self.frame.midX, y: self.frame.midY) : NSPoint(x: area.midX, y: area.midY)
            sizedForVideo = true
            if let restored = box {
                // Same place and size as last time; a video of another shape is fitted inside that size.
                let box = contentRect(forFrameRect: restored).size
                let content = WindowSizing.fitted(video: size, in: box, fraction: 1)
                frame = frameRect(forContentRect: NSRect(origin: .zero, size: content))
                center = NSPoint(x: restored.midX, y: restored.midY)
                frame.origin = NSPoint(x: center.x - frame.width / 2, y: center.y - frame.height / 2)
            } else {
                let content = WindowSizing.fitted(video: size, in: area.size, fraction: Theme.initialWindowFraction)
                frame = frameRect(forContentRect: NSRect(origin: .zero, size: content))
                frame = WindowSizing.frame(around: center, outer: frame.size, in: area)
            }
        }
        guard frame != self.frame else { return }
        sizeByApp { setFrame(frame, display: true) }
    }

    /// The "Window size" setting changed: the open video is sized again. Custom leaves the window alone and drops a
    /// fit that was waiting; the compact window is not touched. A window that cannot be resized now (fullscreen,
    /// zoomed, Picture-in-Picture) is sized when it can.
    func refit(toVideo size: NSSize, mode: WindowSize) {
        switch WindowSizing.refitAction(mode: mode, compactLayout: windowLayout == .compact) {
        case .dropPending: deferredFit = nil
        case .none: break
        case .fit: fit(toVideo: size, mode: mode)
        }
    }

    /// Runs the fit that waited for the window to be normal again, once.
    func runDeferredFit() {
        guard let deferred = deferredFit,
            WindowSizing.deferredFitDue(
                compactLayout: windowLayout == .compact, pip: isPip, fullScreen: styleMask.contains(.fullScreen),
                zoomed: isZoomed, leavingFullScreen: leavingFullScreen)
        else { return }
        deferredFit = nil
        fit(toVideo: deferred.size, mode: deferred.mode, afterCompact: deferred.forced, approved: true)
    }

    /// A picture replaces a picture, or is turned: the window keeps its size and only learns the new shape.
    func keepSize(forVideo size: NSSize) {
        guard size.width > 0, size.height > 0 else { return }
        videoSize = size
        deferredFit = nil
        applyAspect()
        if pipSaved != nil { refitPip() }
    }

    /// The picture was turned a quarter: the window takes the new shape as when a file opens. With the custom size
    /// setting (which leaves the window alone for a new file) the window keeps its size as far as it can: its content
    /// box is refitted to the new shape around the same centre.
    func fitRotated(toVideo size: NSSize, mode: WindowSize) {
        guard size.width > 0, size.height > 0 else { return }
        guard mode == .custom, !isPip, !isZoomed, !styleMask.contains(.fullScreen), windowLayout != .compact,
            let area = (screen ?? NSScreen.main)?.visibleFrame else { return fit(toVideo: size, mode: mode) }
        videoSize = size
        deferredFit = nil
        applyAspect()
        let box = contentRect(forFrameRect: frame).size
        let content = WindowSizing.fitted(video: size, in: box, fraction: 1)
        let outer = frameRect(forContentRect: NSRect(origin: .zero, size: content)).size
        let target = WindowSizing.frame(around: NSPoint(x: frame.midX, y: frame.midY), outer: outer, in: area)
        if target != frame { sizeByApp { setFrame(target, display: true) } }
    }

    /// Whether the window already has a position of its own: restored from the last launch, or sized for a video.
    private var placed: Bool { restoredFrame != nil || sizedForVideo }

    var videoSize: NSSize?
    var aspectLocked = true
    /// The aspect ratio (width / height) forced from the menu; `nil` for Auto. It stays across files.
    var forcedAspect: CGFloat?
    /// A 3D model is open: it has no shape of its own, so the window keeps the shape the user gave it instead of the
    /// aspect ratio of a video seen before.
    var modelOpen = false {
        didSet { if oldValue != modelOpen { applyAspect() } }
    }

    /// Whether the window keeps the video's aspect ratio. A 360 video does not: its picture is shown
    /// through a perspective view that fills any window shape (Windows only fits the first size).
    func setAspectLocked(_ locked: Bool) {
        aspectLocked = locked
        applyAspect()
    }

    /// The aspect ratio menu changed: an open Picture-in-Picture window follows the new shape.
    func setForcedAspect(_ ratio: CGFloat?) {
        forcedAspect = ratio
        if isPip, videoSize != nil { refitPip() }
    }

    func applyAspect() {
        if aspectLocked, !modelOpen, windowLayout != .compact, let videoSize {
            contentAspectRatio = videoSize
        } else {
            // Setting the resize increments replaces any aspect ratio.
            contentResizeIncrements = NSSize(width: 1, height: 1)
        }
    }

    /// Called by the delegate when the user starts dragging a window edge. A "Custom" fit that waited for the window
    /// to be normal would jump in the middle of the drag: the shape being given takes its place.
    func noteUserResize() {
        if let deferredFit, deferredFit.mode == .custom, !deferredFit.forced { self.deferredFit = nil }
        noteUserShape()
        heightAtResizeStart = contentLayoutRect.height
    }

    /// Going to fullscreen and coming back count as the user's doing, as on Windows.
    func noteWillExitFullScreen() {
        noteUserShape()
        leavingFullScreen = true
    }

    func noteWillEnterFullScreen() {
        noteUserShape()
        frameBeforeFullScreen = frame
        if windowLayout == .compact {
            // A maximum height would stop fullscreen: the limits come back when it ends.
            liftAudioSizeLimits()
            audioFitPending = true
        }
    }

    /// What to remember for the next launch: the windowed frame, even when quitting from fullscreen or
    /// Picture-in-Picture (the core's order: audio window, Picture-in-Picture, fullscreen).
    /// `nil` when the compact window is open and no video window came before it: the saved frame stays.
    var rememberedGeometry: WindowGeometry? {
        var active: [WindowModeMemory] = []
        if windowLayout == .compact {
            active.append(WindowModeMemory(
                mode: .audio, before: videoFrameBeforeAudio.map { WindowMemory.geometry(for: $0, maximized: false) }))
        }
        if let pipSaved {
            active.append(WindowModeMemory(mode: .pip, before: WindowMemory.geometry(for: pipSaved.frame, maximized: isZoomed)))
        }
        if styleMask.contains(.fullScreen) {
            active.append(WindowModeMemory(
                mode: .fullscreen, before: frameBeforeFullScreen.map { WindowMemory.geometry(for: $0, maximized: isZoomed) }))
        }
        return windowToRemember(active: active, current: WindowMemory.geometry(for: frame, maximized: isZoomed))
    }

    var pipReturnsToFullScreen = false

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

    override func otherMouseDown(with event: NSEvent) {
        if let input { input.otherMouseDown(event) } else { super.otherMouseDown(with: event) }
    }

    override func otherMouseDragged(with event: NSEvent) {
        if let input { input.otherMouseDragged(event) } else { super.otherMouseDragged(with: event) }
    }

    override func otherMouseUp(with event: NSEvent) {
        if let input { input.otherMouseUp(event) } else { super.otherMouseUp(with: event) }
    }

    override func scrollWheel(with event: NSEvent) {
        if let input { input.scrollWheel(event) } else { super.scrollWheel(with: event) }
    }

    override func magnify(with event: NSEvent) {
        if let input { input.magnify(event) } else { super.magnify(with: event) }
    }
}
