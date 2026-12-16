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
    /// The pass that projects 360 video; created on first use, on the GL thread.
    fileprivate let sphere = SpherePass()
    /// Size of the current video, from the main thread.
    fileprivate var videoSize = CGSize.zero
    private let frameLock = NSLock()
    private var frameReady = true
    private var sphereObserver: Any?

    override init() {
        super.init()
        sphereObserver = NotificationCenter.default.addObserver(forName: .lanternaSphereChanged, object: nil, queue: .main) { [weak self] note in
            guard let self else { return }
            if let size = note.userInfo?["videoSize"] as? CGSize { videoSize = size }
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
        let attributes: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(UInt32(kCGLOGLPVersion_3_2_Core.rawValue)),
            kCGLPFAAccelerated, kCGLPFADoubleBuffer, kCGLPFAColorSize, CGLPixelFormatAttribute(24),
            CGLPixelFormatAttribute(0),
        ]
        var format: CGLPixelFormatObj?
        var count: GLint = 0
        CGLChoosePixelFormat(attributes, &format, &count)
        pixelFormat = format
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
        frameLock.withLock { frameReady = true }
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

    init(renderer: GLRenderer) {
        self.renderer = renderer
        super.init()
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
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Context

    override func copyCGLPixelFormat(forDisplayMask mask: UInt32) -> CGLPixelFormatObj {
        CGLRetainPixelFormat(renderer.pixelFormat ?? super.copyCGLPixelFormat(forDisplayMask: mask))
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
        if let player = renderer.player, width > 0, height > 0 {
            var framebuffer: GLint = 0
            glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &framebuffer)
            let projection = player.projection()
            if projection.kind == .equirectangular, renderer.sphere.prepare(video: renderer.videoSize == .zero ? CGSize(width: Int(width), height: Int(height)) : renderer.videoSize) {
                // 360: mpv renders the flat picture into the offscreen texture (only when it has a new
                // frame), then the layer shows the perspective view of it.
                let pass = renderer.sphere
                if renderer.takeFrameReady() || pass.isEmpty {
                    let result = try? player.renderFrame(fbo: GLint(pass.framebuffer), width: pass.size.width, height: pass.size.height, flipY: false)
                    drewFrame = result ?? false
                    if result != nil { pass.filled() }
                }
                glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
                if pass.isEmpty {
                    glClearColor(0, 0, 0, 1)
                    glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
                } else {
                    pass.draw(
                        .init(view: player.view(), stereo: projection.stereo, coverageH: projection.coverageH, coverageV: projection.coverageV),
                        width: width, height: height)
                }
            } else {
                // Always renders: the layer's buffer is fresh on every draw, so mpv redraws its last frame
                // when there is no new one. This layer's framebuffer is not 0 and arrives upside down, so ask
                // the core to flip. The result tells whether the frame is new.
                _ = renderer.takeFrameReady()
                let result = try? player.renderFrame(fbo: framebuffer, width: width, height: height, flipY: true)
                drewFrame = result ?? false
                if result == nil {
                    glClearColor(0, 0, 0, 1)
                    glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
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

    /// Starts showing the renderer's frames. Until then the view is just black.
    func show(renderer: any VideoRenderer) {
        guard videoLayer == nil, let container = layer else { return }
        let video = renderer.makeLayer()
        video.contentsScale = window?.backingScaleFactor ?? 2
        video.frame = container.bounds
        video.onDraw = pendingOnDraw
        container.addSublayer(video)
        videoLayer = video
        video.setNeedsDisplay()
    }
}
