import AppKit
import LanternaCore
import OpenGL.GL3

private let openGLLibrary = dlopen("/System/Library/Frameworks/OpenGL.framework/OpenGL", RTLD_LAZY)

/// What the rest of the app needs from the renderer (kept as a protocol so that the deprecated OpenGL
/// classes are named in this file only).
protocol VideoRenderer: AnyObject, Sendable {
    /// Attaches the player's renderer. Safe to call off the main thread; call before `Player.open`.
    func attach(player: Player) throws
    /// Frees the player's renderer with the OpenGL context current. Call before `Player.shutdown`.
    func detach()
    /// The layer that draws this renderer's frames. Call on the main thread.
    func makeLayer() -> any VideoLayer
    /// A file finished loading. Its first frame is held until its colours are known (HDR or not), so an
    /// HDR video starts in EDR without a flash of the SDR picture. `headroom`: see `screenChanged`. Main thread.
    func fileLoaded(hasVideo: Bool, headroom: CGFloat)
    /// The EDR headroom of the screen showing the video changed (1 = no EDR). Main thread.
    func screenChanged(headroom: CGFloat)
    /// Called on the main thread when the layer must be replaced by a new `makeLayer()` (the output switched
    /// between SDR and EDR, which use different pixel formats).
    var onLayerChange: (() -> Void)? { get set }
}

/// Creates the OpenGL pixel format and context and the player's renderer on them. None of it needs
/// the main thread, so startup does it in the background, in parallel with AppKit's own start.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
@objc(LanternaGLRenderer)
final class GLRenderer: NSObject, RenderHost, VideoRenderer, @unchecked Sendable {
    fileprivate(set) var player: Player?
    fileprivate(set) var pixelFormat: CGLPixelFormatObj?
    fileprivate(set) var context: CGLContextObj?
    /// Set and read on the main thread only.
    fileprivate weak var layer: CALayer?
    /// A frame was consumed unseen while its colours were checked (main thread only).
    fileprivate var renderAfterCheck = false
    /// The pass that projects 360 video; created on first use, on the GL thread.
    fileprivate let sphere = SpherePass()
    /// Size of the current video, from the main thread.
    fileprivate var videoSize = CGSize.zero
    /// The "Level horizon" setting, as the last notification said (read by the dual-fisheye pass).
    fileprivate var levelHorizon: Bool {
        get { frameLock.withLock { _levelHorizon } }
        set { frameLock.withLock { _levelHorizon = newValue } }
    }
    private var _levelHorizon = true
    private let frameLock = NSCondition()
    private var frameReady = true
    private var sphereObserver: Any?

    // Colour output (HDR on EDR screens), all under `frameLock`.
    /// What mpv and the layer are set up for.
    private var output = ColourOutput.sdr
    /// Whether the current file's colours are known. While not, its frames are not shown (see `colourPending`).
    private var colour = ColourCheck.decided
    /// `video-params/gamma` of the current video, once known.
    private var gamma: String?
    /// Whether the current file has a picture.
    private var hasVideo = false
    /// EDR headroom of the video's screen.
    private var headroom: CGFloat = 1
    /// Reads mpv's video parameters and sets its options away from the main thread and from mpv's callbacks.
    private let colourQueue = DispatchQueue(label: "lanterna.colour", qos: .userInteractive)
    var onLayerChange: (() -> Void)?
    /// The 16-bit float pixel format of an EDR layer, made on first use (main thread).
    fileprivate private(set) lazy var floatPixelFormat: CGLPixelFormatObj? = Self.choosePixelFormat(float: true)

    private enum ColourCheck {
        /// Known (or nothing to check).
        case decided
        /// A file loaded; query its colours on the next frame.
        case unchecked
        /// The query (and the option changes it may lead to) is running.
        case querying
        /// The output changes: mpv's options are being set.
        case switching
        /// mpv's options are set; the main thread redraws or replaces the layer.
        case switched
    }

    override init() {
        super.init()
        sphereObserver = NotificationCenter.default.addObserver(forName: .lanternaSphereChanged, object: nil, queue: .main) { [weak self] note in
            guard let self else { return }
            if let size = note.userInfo?["videoSize"] as? CGSize { videoSize = size }
            if let level = note.userInfo?["levelHorizon"] as? Bool { levelHorizon = level }
            layer?.setNeedsDisplay()
        }
    }

    deinit { if let sphereObserver { NotificationCenter.default.removeObserver(sphereObserver) } }

    /// Whether mpv announced a frame since the last time it was rendered; clears the flag. A redraw caused
    /// by the 360 view alone reuses the picture already in the offscreen texture.
    fileprivate func takeFrameReady() -> Bool {
        frameLock.withLock {
            defer { frameReady = false }
            return frameReady
        }
    }

    func makeLayer() -> any VideoLayer { GLVideoLayer(renderer: self) }

    /// The output the layer is set up for.
    fileprivate var currentOutput: ColourOutput { frameLock.withLock { output } }

    /// Whether a new file's colours are still being checked or its output is being switched. Its frames are
    /// then rendered but not shown: mpv's video thread waits for each frame to be rendered, and reading mpv's
    /// properties or setting its options can wait for that thread, so holding the frame back would stall the
    /// check (up to mpv's 200 ms timeout).
    fileprivate var colourPending: Bool { frameLock.withLock { colour != .decided } }

    /// Whether the output is set up in mpv and only waits for the main thread: a frame is then left for the
    /// next draw (or the new layer) instead of being rendered for nothing.
    fileprivate var awaitsOutput: Bool { frameLock.withLock { colour == .switched } }

    /// Waits (main thread, inside a draw, after the new frame was rendered) while the colour query runs, at
    /// most `timeout` seconds.
    fileprivate func waitForColour(timeout: TimeInterval) {
        let deadline = Date(timeIntervalSinceNow: timeout)
        frameLock.lock()
        defer { frameLock.unlock() }
        while colour == .querying, frameLock.wait(until: deadline) {}
    }

    func fileLoaded(hasVideo: Bool, headroom: CGFloat) {
        let query = frameLock.withLock {
            self.headroom = headroom
            self.hasVideo = hasVideo
            gamma = nil
            // Without an EDR screen nothing changes whatever the video is: no check (a later move to an EDR
            // screen checks then).
            guard hasVideo, headroom > 1 || output.isEDR else { colour = .decided; return false }
            // The first frame can be announced before this call reaches the main thread.
            colour = frameReady ? .querying : .unchecked
            return frameReady
        }
        if query { colourQueue.async { [weak self] in self?.checkColour() } }
    }

    func screenChanged(headroom: CGFloat) {
        let recheck: String?? = frameLock.withLock {
            guard headroom != self.headroom else { return nil }
            self.headroom = headroom
            // A file still being checked picks the new headroom up by itself. A playing one switches while
            // it keeps drawing (a frame may show in the old output: this follows a move between screens).
            guard colour == .decided, hasVideo else { return nil }
            return .some(gamma)
        }
        guard let recheck else { return }
        colourQueue.async { [weak self] in
            if let gamma = recheck { self?.decide(gamma: gamma) } else { self?.checkColour() }
        }
    }

    /// Colour queue: reads the video's transfer curve. Until mpv knows it (the video output is not configured
    /// yet), the next frame asks again.
    private func checkColour() {
        let value = try? player?.mpvProperty(name: "video-params/gamma")
        guard let value, !value.isEmpty else {
            frameLock.withLock {
                if colour == .querying { colour = .unchecked }
                frameLock.broadcast()
            }
            return
        }
        decide(gamma: value)
    }

    /// Colour queue: picks the output for `gamma` and the current screen. When it is the current one the
    /// waiting draw goes on at once; otherwise mpv's options are set, then the layer redraws (a new layer
    /// when the pixel format changes).
    private func decide(gamma: String) {
        let (wanted, current) = frameLock.withLock {
            let wanted = HDRPolicy.output(gamma: gamma, headroom: headroom)
            defer { output = wanted }
            self.gamma = gamma
            // `.querying` is this file's check; a check started by a screen change leaves the state alone.
            if colour == .querying { colour = wanted == output ? .decided : .switching }
            frameLock.broadcast()
            return (wanted, output)
        }
        guard wanted != current else {
            DispatchQueue.main.async { [weak self] in self?.layer?.setNeedsDisplay() }
            return
        }
        if let player {
            for option in HDRPolicy.mpvOptions(wanted) {
                do { try player.setMpvProperty(name: option.key, value: option.value) } catch {
                    Log.error("hdr: cannot set \(option.key)=\(option.value): \(error)")
                }
            }
        }
        frameLock.withLock { if colour == .switching { colour = .switched } }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            frameLock.withLock { if self.colour == .switched { self.colour = .decided } }
            if wanted.isEDR != current.isEDR, let onLayerChange {
                onLayerChange()
            } else {
                layer?.setNeedsDisplay()
            }
        }
    }

    func attach(player: Player) throws {
        guard let format = makePixelFormat(), let ctx = makeContext(format) else {
            throw GLError.noContext
        }
        CGLSetCurrentContext(ctx)
        defer { CGLSetCurrentContext(nil) }
        try player.attachGlRenderer(host: self)
        self.player = player
    }

    func detach() {
        guard let player, let context else { return }
        CGLSetCurrentContext(context)
        sphere.free()
        player.detachRenderer()
        CGLSetCurrentContext(nil)
        self.player = nil
    }

    enum GLError: Error { case noContext }

    private func makePixelFormat() -> CGLPixelFormatObj? {
        if let pixelFormat { return pixelFormat }
        pixelFormat = Self.choosePixelFormat(float: false)
        return pixelFormat
    }

    /// 8-bit colour for SDR; 16-bit half float per channel for EDR, where values above 1 are brighter than SDR
    /// white. The context is made from the 8-bit format: the layer's buffer follows the format the layer asks
    /// for, so one context (and mpv's renderer on it) serves both.
    private static func choosePixelFormat(float: Bool) -> CGLPixelFormatObj? {
        var attributes: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(UInt32(kCGLOGLPVersion_3_2_Core.rawValue)),
            kCGLPFAAccelerated, kCGLPFADoubleBuffer,
        ]
        attributes += float
            ? [kCGLPFAColorFloat, kCGLPFAColorSize, CGLPixelFormatAttribute(64)]
            : [kCGLPFAColorSize, CGLPixelFormatAttribute(24)]
        attributes.append(CGLPixelFormatAttribute(0))
        var format: CGLPixelFormatObj?
        var count: GLint = 0
        CGLChoosePixelFormat(attributes, &format, &count)
        return format
    }

    private func makeContext(_ format: CGLPixelFormatObj) -> CGLContextObj? {
        if let context { return context }
        var created: CGLContextObj?
        CGLCreateContext(format, nil, &created)
        context = created
        return created
    }

    // MARK: RenderHost

    func getProcAddress(name: String) -> UInt64 {
        guard let symbol = dlsym(openGLLibrary, name) else { return 0 }
        return UInt64(UInt(bitPattern: symbol))
    }

    func onFrameReady() {
        // Never calls mpv from here (libmpv forbids it in this callback): the colour query runs on its queue.
        let check = frameLock.withLock {
            frameReady = true
            guard colour == .unchecked else { return false }
            colour = .querying
            return true
        }
        if check { colourQueue.async { [weak self] in self?.checkColour() } }
        DispatchQueue.main.async { [weak self] in self?.layer?.setNeedsDisplay() }
    }
}

/// `CAOpenGLLayer` that draws mpv's frames into the renderer's OpenGL context: it asks the player to
/// render into the layer's framebuffer.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class GLVideoLayer: CAOpenGLLayer, @unchecked Sendable {
    /// Called on the main thread after each draw with whether a new video frame was drawn.
    var onDraw: ((Bool) -> Void)?

    private let renderer: GLRenderer
    /// Whether this layer shows EDR (16-bit float buffer, Display P3 PQ colours); fixed for the layer's life.
    private let edr: Bool

    init(renderer: GLRenderer) {
        self.renderer = renderer
        edr = renderer.currentOutput.isEDR && renderer.floatPixelFormat != nil
        super.init()
        if edr {
            wantsExtendedDynamicRangeContent = true
            colorspace = CGColorSpace(name: CGColorSpace.displayP3_PQ)
        }
        isAsynchronous = false
        isOpaque = true
        // A fresh buffer is handed out for every draw, so a resize must redraw (also while paused).
        needsDisplayOnBoundsChange = true
        autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
        backgroundColor = Theme.background.cgColor
        renderer.layer = self
    }

    override init(layer: Any) {
        guard let other = layer as? GLVideoLayer else { fatalError("unexpected layer copy") }
        renderer = other.renderer
        edr = other.edr
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Context

    override func copyCGLPixelFormat(forDisplayMask mask: UInt32) -> CGLPixelFormatObj {
        let format = edr ? renderer.floatPixelFormat : renderer.pixelFormat
        return CGLRetainPixelFormat(format ?? super.copyCGLPixelFormat(forDisplayMask: mask))
    }

    override func copyCGLContext(forPixelFormat pf: CGLPixelFormatObj) -> CGLContextObj {
        CGLRetainContext(renderer.context ?? super.copyCGLContext(forPixelFormat: pf))
    }

    // MARK: Drawing

    override func canDraw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) -> Bool {
        true
    }

    override func draw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) {
        let width = Int32(bounds.width * contentsScale)
        let height = Int32(bounds.height * contentsScale)
        var drewFrame = false
        if let player = renderer.player, width > 0, height > 0, !renderer.awaitsOutput {
            var framebuffer: GLint = 0
            glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &framebuffer)
            let projection = player.shownProjection()
            let newFrame = renderer.takeFrameReady()
            // A new file's colours are being checked, or its output is switching.
            let pending = renderer.colourPending
            // A frame consumed during the check was not shown: render it (mpv redraws it) now.
            let afterCheck = !pending && renderer.renderAfterCheck
            if !pending { renderer.renderAfterCheck = false }
            if projection.isSphere, renderer.sphere.prepare(video: renderer.videoSize == .zero ? CGSize(width: Int(width), height: Int(height)) : renderer.videoSize, float: edr) {
                // 360: mpv renders the flat picture into the offscreen texture (only when it has a new
                // frame), then the layer shows the perspective view of it.
                let pass = renderer.sphere
                if newFrame || pass.isEmpty || afterCheck {
                    let result = try? player.renderFrame(fbo: GLint(pass.framebuffer), width: pass.size.width, height: pass.size.height, flipY: false)
                    drewFrame = result ?? false || (afterCheck && result != nil)
                    if result != nil { pass.filled() }
                }
                glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
                if pass.isEmpty {
                    glClearColor(0, 0, 0, 1)
                    glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
                } else {
                    pass.draw(
                        .init(
                            view: player.view(), stereo: projection.stereo, coverageH: projection.coverageH, coverageV: projection.coverageV,
                            lenses: projection.lenses, level: renderer.levelHorizon),
                        width: width, height: height)
                }
            } else {
                // Always renders: the layer's buffer is fresh on every draw, so mpv redraws its last frame
                // when there is no new one. This layer's framebuffer is not 0 and arrives upside down, so ask
                // the core to flip. The result tells whether the frame is new.
                let result = try? player.renderFrame(fbo: framebuffer, width: width, height: height, flipY: true)
                drewFrame = result ?? false || (afterCheck && result != nil)
                if result == nil {
                    glClearColor(0, 0, 0, 1)
                    glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
                }
            }
            if pending {
                // The colour check reads from mpv, which waits until its video thread got this frame rendered:
                // now the check ends within a few ms. When the output stays (an SDR file) the frame is shown
                // as is, rendered once as before.
                if newFrame { renderer.waitForColour(timeout: 0.03) }
                if renderer.colourPending {
                    // The output switches (or the check is slow): the frame is not shown. Once the output is
                    // set up (a new layer for EDR), mpv redraws it with the right options.
                    glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
                    glDisable(GLenum(GL_SCISSOR_TEST))
                    glClearColor(0, 0, 0, 1)
                    glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
                    if newFrame || drewFrame { renderer.renderAfterCheck = true }
                    drewFrame = false
                }
            }
            // mpv may leave another framebuffer bound.
            glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
        } else {
            glClearColor(0, 0, 0, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
        }
        glFlush()
        super.draw(inCGLContext: ctx, pixelFormat: pf, forLayerTime: t, displayTime: ts)
        if drewFrame { renderer.player?.reportSwap() }
        if drewFrame { Timing.mark("frameDrawn") }
        onDraw?(drewFrame)
    }
}

/// What `VideoView` needs from its layer.
protocol VideoLayer: CALayer {
    var onDraw: ((Bool) -> Void)? { get set }
}

@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
extension GLVideoLayer: VideoLayer {}

/// Creates the renderer; may run on any thread. The class is found by name so that the callers
/// do not have to carry the OpenGL deprecation: it is acknowledged in this file only.
func makeVideoRenderer() -> any VideoRenderer {
    guard let type = NSClassFromString("LanternaGLRenderer") as? NSObject.Type,
          let renderer = type.init() as? any VideoRenderer
    else { fatalError("LanternaGLRenderer is missing") }
    return renderer
}

/// Hosts the video layer. It never draws controls and lets every mouse event through.
final class VideoView: NSView {
    private var videoLayer: (any VideoLayer)?
    private var renderer: (any VideoRenderer)?
    private var screenObservers: [Any] = []

    private var pendingOnDraw: ((Bool) -> Void)?

    var onDraw: ((Bool) -> Void)? {
        get { pendingOnDraw }
        set { pendingOnDraw = newValue; videoLayer?.onDraw = newValue }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        autoresizingMask = [.width, .height]
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func makeBackingLayer() -> CALayer {
        let container = CALayer()
        container.backgroundColor = Theme.background.cgColor
        return container
    }

    override func layout() {
        super.layout()
        // The video layer is a sublayer (the view manages only the container), so it follows the bounds by hand.
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        videoLayer?.frame = bounds
        CATransaction.commit()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var acceptsFirstResponder: Bool { false }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        videoLayer?.contentsScale = window?.backingScaleFactor ?? 2
    }

    /// How far above SDR white the window's screen can show (1 = no EDR). The potential value, not the current
    /// one: macOS raises the current headroom only once EDR content is on screen.
    var edrHeadroom: CGFloat {
        window?.screen?.maximumPotentialExtendedDynamicRangeColorComponentValue ?? 1
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        screenObservers.forEach(NotificationCenter.default.removeObserver)
        screenObservers = []
        guard let window else { return }
        // Moving to another screen, or the screen's settings changing (HDR switched on or off), changes the
        // headroom; full screen stays on the same screen, so the output stays.
        let update: (Notification) -> Void = { [weak self] _ in
            guard let self else { return }
            renderer?.screenChanged(headroom: edrHeadroom)
        }
        screenObservers = [
            NotificationCenter.default.addObserver(forName: NSWindow.didChangeScreenNotification, object: window, queue: .main, using: update),
            NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main, using: update),
        ]
    }

    deinit { screenObservers.forEach(NotificationCenter.default.removeObserver) }

    /// Starts showing the renderer's frames. Until then the view is just black.
    func show(renderer: any VideoRenderer) {
        guard videoLayer == nil, let container = layer else { return }
        self.renderer = renderer
        renderer.onLayerChange = { [weak self] in self?.replaceLayer() }
        renderer.screenChanged(headroom: edrHeadroom)
        let video = renderer.makeLayer()
        video.contentsScale = window?.backingScaleFactor ?? 2
        video.frame = container.bounds
        video.onDraw = pendingOnDraw
        container.addSublayer(video)
        videoLayer = video
        video.setNeedsDisplay()
    }

    /// Swaps in a new layer from the renderer (its pixel format follows the SDR or EDR output) in one
    /// transaction, so the old picture stays until the new layer has drawn.
    private func replaceLayer() {
        guard let old = videoLayer, let renderer, let container = layer else { return }
        let video = renderer.makeLayer()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        video.contentsScale = old.contentsScale
        video.frame = old.frame
        video.onDraw = pendingOnDraw
        old.onDraw = nil
        container.replaceSublayer(old, with: video)
        videoLayer = video
        video.setNeedsDisplay()
        CATransaction.commit()
    }
}
