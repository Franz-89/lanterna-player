import AppKit

/// The single player window: black, dark, content under a transparent title bar.
final class PlayerWindow: NSWindow {
    private(set) var userResized = false
    private var sizedForVideo = false

    init() {
        let screen = NSScreen.main ?? NSScreen.screens[0]
        let size = Geometry.fittedContentSize(
            video: Theme.emptyContentSize, in: screen.visibleFrame.size, fraction: Theme.initialWindowFraction)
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
    }

    override var canBecomeKey: Bool { true }

    /// Fixes the window's aspect ratio to the video's and, the first time and only if the user has not
    /// resized the window, resizes it to ~70 % of the screen's visible frame, keeping the centre.
    func fit(toVideo size: NSSize) {
        guard size.width > 0, size.height > 0 else { return }
        contentAspectRatio = size
        guard !sizedForVideo else { return }
        sizedForVideo = true
        guard !userResized, !styleMask.contains(.fullScreen), let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        let content = Geometry.fittedContentSize(video: size, in: area.size, fraction: Theme.initialWindowFraction)
        var frame = frameRect(forContentRect: NSRect(origin: .zero, size: content))
        frame.origin = NSPoint(x: area.midX - frame.width / 2, y: area.midY - frame.height / 2)
        setFrame(frame, display: true)
    }

    /// Called by the delegate when the user starts dragging a window edge.
    func noteUserResize() { userResized = true }
}
