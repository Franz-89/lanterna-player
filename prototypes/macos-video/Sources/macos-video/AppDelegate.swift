import AppKit
import CMpv

final class AppDelegate: NSObject, NSApplicationDelegate {
    let options: Options
    var window: PlayerWindow!
    var mpv: Mpv!
    var widView: WidVideoView?
    var glView: GLVideoView?
    let cacheDir: String
    private var finished = false

    init(options: Options) {
        self.options = options
        cacheDir = NSHomeDirectory() + "/Library/Caches/lanterna-proto/" + options.mode.rawValue
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        buildWindow()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        Timing.markWindow()
        log("WINDOW_ID \(window.windowNumber)")
        DispatchQueue.global(qos: .userInteractive).async { self.startMpv() }
        // Failsafe so a broken file never hangs a measurement run.
        DispatchQueue.main.asyncAfter(deadline: .now() + (options.captureDir == nil ? 20 : 60)) {
            log("TIMEOUT")
            self.finish()
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    // MARK: Window

    private func buildWindow() {
        let screen = NSScreen.main ?? NSScreen.screens[0]
        let vf = screen.visibleFrame
        let size = NSSize(width: (vf.width * 0.7).rounded(), height: (vf.height * 0.7).rounded())
        let frame = NSRect(x: vf.midX - size.width / 2, y: vf.midY - size.height / 2, width: size.width, height: size.height)
        window = PlayerWindow(contentRect: frame, styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .darkAqua)
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.backgroundColor = .black
        window.isReleasedWhenClosed = false
        window.title = "Lanterna prototype"

        let root = RootView(frame: NSRect(origin: .zero, size: size))
        root.wantsLayer = true
        root.layer?.backgroundColor = NSColor.black.cgColor
        window.contentView = root

        let video: NSView
        switch options.mode {
        case .wid: let v = WidVideoView(frame: root.bounds); widView = v; video = v
        case .render: let v = GLVideoView(frame: root.bounds); glView = v; video = v
        }
        root.addSubview(video)

        let bar = ControlBar()
        bar.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(bar)
        NSLayoutConstraint.activate([
            bar.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 16),
            bar.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -16),
            bar.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -16),
            bar.heightAnchor.constraint(equalToConstant: 56),
        ])
        if options.mode == .render { glView?.glLayer.contentsScale = window.backingScaleFactor }
    }

    // MARK: mpv

    /// Background thread: configure and start mpv, then load the file.
    private func startMpv() {
        try? FileManager.default.createDirectory(atPath: cacheDir, withIntermediateDirectories: true)
        let m = Mpv()
        mpv = m
        m.option("hwdec", "auto-safe")
        m.option("osc", "no")
        m.option("osd-level", "0")
        m.option("input-default-bindings", "no")
        m.option("input-vo-keyboard", "no")
        m.option("keep-open", "yes")
        m.option("idle", "yes")
        m.option("terminal", "no")
        m.option("gpu-shader-cache-dir", cacheDir)
        switch options.mode {
        case .wid:
            m.option("vo", "gpu-next")
            m.option("gpu-context", "macvk")
            m.setWid(widView!)
        case .render:
            m.option("vo", "libmpv")
        }
        for (k, v) in options.extra { m.option(k, v) }

        m.onFileLoaded = { Timing.markLoaded(); if !self.options.measure { log("FILE_LOADED \(Timing.nowMs()) ms") } }
        m.onVideoReconfig = { log("VIDEO_RECONFIG \(Timing.nowMs()) ms") }
        m.onEndFile = { reason, error in
            // reason 0 = EOF, 4 = error. A failed load never reaches a first frame.
            if error < 0 { DispatchQueue.main.async { self.finish() } }
        }
        if options.mode == .wid {
            m.onPlaybackRestart = {
                // First frame in wid mode: PLAYBACK_RESTART after FILE_LOADED, as on Windows.
                if Timing.markFirstFrame() { DispatchQueue.main.async { self.firstFrame() } }
            }
        }
        guard m.initialize() else { return }
        Thread.detachNewThread { m.runEventLoop() }

        switch options.mode {
        case .wid:
            m.command(["loadfile", options.file])
        case .render:
            DispatchQueue.main.async {
                let layer = self.glView!.glLayer
                layer.mpv = m
                layer.fileLoaded = { Timing.isLoaded }
                layer.onFirstFrameDrawn = {
                    if Timing.markFirstFrame() { self.firstFrame() }
                }
                layer.onRenderReady = {
                    DispatchQueue.global().async { m.command(["loadfile", self.options.file]) }
                }
                layer.setNeedsDisplay()
            }
        }
    }

    // MARK: Lifecycle

    private func firstFrame() {
        log("FIRST_FRAME \(Timing.nowMs()) ms")
        reportViews()
        if options.measure { finish() } else if options.captureDir != nil || options.inputTest || options.fullscreenTest || options.resizeTest {
            DispatchQueue.global().async { self.runTests() }
        }
    }

    func finish() {
        if finished { return }
        finished = true
        if options.measure { Timing.emit(impl: "macos-proto-\(options.mode.rawValue)") }
        glView?.glLayer.shutdown()
        let m = mpv
        DispatchQueue.global().async {
            if let m { mpv_terminate_destroy(m.handle) }
            exit(0)
        }
    }
}
