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
    /// Handles keys, scrolling, gestures and clicks on the video.
    var input: InputController?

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

    /// Fixes the window's aspect ratio to the video's and, the first time and only if the user has not
    /// resized the window, resizes it to ~70 % of the screen's visible frame, keeping the centre.
    func fit(toVideo size: NSSize) {
        guard size.width > 0, size.height > 0 else { return }
        videoSize = size
        applyAspect()
        guard !sizedForVideo else { return }
        sizedForVideo = true
        guard !userResized, !styleMask.contains(.fullScreen), let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        var frame: NSRect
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
        guard frame != self.frame else { return }
        setFrame(frame, display: true)
    }

    private var videoSize: NSSize?
    private var aspectLocked = true

    /// Whether the window keeps the video's aspect ratio. A 360 video does not: its picture is shown
    /// through a perspective view that fills any window shape (Windows only fits the first size).
    func setAspectLocked(_ locked: Bool) {
        aspectLocked = locked
        applyAspect()
    }

    private func applyAspect() {
        if aspectLocked, let videoSize {
            contentAspectRatio = videoSize
        } else {
            // Setting the resize increments replaces any aspect ratio.
            contentResizeIncrements = NSSize(width: 1, height: 1)
        }
    }

    /// Called by the delegate when the user starts dragging a window edge.
    func noteUserResize() { userResized = true }

    func noteWillEnterFullScreen() { frameBeforeFullScreen = frame }

    /// What to remember for the next launch: the windowed frame, even when quitting from fullscreen.
    var rememberedGeometry: WindowGeometry {
        let windowed = styleMask.contains(.fullScreen) ? (frameBeforeFullScreen ?? frame) : frame
        return WindowMemory.geometry(for: windowed, maximized: isZoomed)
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
