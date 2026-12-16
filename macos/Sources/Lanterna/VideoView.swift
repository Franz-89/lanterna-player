import AppKit
import LanternaCore
import OpenGL.GL3

private let openGLLibrary = dlopen("/System/Library/Frameworks/OpenGL.framework/OpenGL", RTLD_LAZY)

/// `CAOpenGLLayer` that draws mpv's frames: it owns the OpenGL context, hands the player the
/// functions it needs through `RenderHost`, and asks the player to render into the layer's framebuffer.
/// OpenGL is deprecated by Apple but is the render API mpv supports on macOS; the deprecation is
/// acknowledged on this type so that the build stays free of warnings.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class GLVideoLayer: CAOpenGLLayer, RenderHost, @unchecked Sendable {
    /// Called on the main thread after each draw with whether a new video frame was drawn.
    var onDraw: ((Bool) -> Void)?

    private var player: Player?
    private var pixelFormat: CGLPixelFormatObj?
    private var context: CGLContextObj?

    override init() {
        super.init()
        isAsynchronous = false
        isOpaque = true
        // A fresh buffer is handed out for every draw, so a resize must redraw (also while paused).
        needsDisplayOnBoundsChange = true
        autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
        backgroundColor = Theme.background.cgColor
    }

    override init(layer: Any) { super.init(layer: layer) }

    required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Context

    override func copyCGLPixelFormat(forDisplayMask mask: UInt32) -> CGLPixelFormatObj {
        let format = makePixelFormat() ?? super.copyCGLPixelFormat(forDisplayMask: mask)
        return CGLRetainPixelFormat(format)
    }

    override func copyCGLContext(forPixelFormat pf: CGLPixelFormatObj) -> CGLContextObj {
        let ctx = ensureContext(pf) ?? super.copyCGLContext(forPixelFormat: pf)
        return CGLRetainContext(ctx)
    }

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

    private func ensureContext(_ format: CGLPixelFormatObj) -> CGLContextObj? {
        if let context { return context }
        var created: CGLContextObj?
        CGLCreateContext(format, nil, &created)
        context = created
        return created
    }

    // MARK: Renderer lifetime

    /// Creates the OpenGL context and attaches the player's renderer with that context current.
    /// Call before `Player.open`.
    func attach(player: Player) throws {
        guard let format = makePixelFormat(), let ctx = ensureContext(format) else {
            throw GLError.noContext
        }
        CGLSetCurrentContext(ctx)
        defer { CGLSetCurrentContext(nil) }
        try player.attachGlRenderer(host: self)
        self.player = player
    }

    /// Frees the player's renderer with the OpenGL context current. Call before `Player.shutdown`.
    func detach() {
        guard let player, let context else { return }
        CGLSetCurrentContext(context)
        player.detachRenderer()
        CGLSetCurrentContext(nil)
        self.player = nil
    }

    enum GLError: Error { case noContext }

    // MARK: RenderHost

    func getProcAddress(name: String) -> UInt64 {
        guard let symbol = dlsym(openGLLibrary, name) else { return 0 }
        return UInt64(UInt(bitPattern: symbol))
    }

    func onFrameReady() {
        DispatchQueue.main.async { [weak self] in self?.setNeedsDisplay() }
    }

    // MARK: Drawing

    override func canDraw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) -> Bool {
        true
    }

    override func draw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) {
        let width = Int32(bounds.width * contentsScale)
        let height = Int32(bounds.height * contentsScale)
        var drewFrame = false
        if let player, width > 0, height > 0 {
            var framebuffer: GLint = 0
            glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &framebuffer)
            // Always renders: the layer's buffer is fresh on every draw, so mpv redraws its last frame
            // when there is no new one. This layer's framebuffer is not 0 and arrives upside down, so ask
            // the core to flip. The result tells whether the frame is new.
            let result = try? player.renderFrame(fbo: framebuffer, width: width, height: height, flipY: true)
            drewFrame = result ?? false
            if result == nil {
                glClearColor(0, 0, 0, 1)
                glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
            }
            // mpv may leave another framebuffer bound.
            glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
        } else {
            glClearColor(0, 0, 0, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
        }
        glFlush()
        super.draw(inCGLContext: ctx, pixelFormat: pf, forLayerTime: t, displayTime: ts)
        if drewFrame { player?.reportSwap() }
        onDraw?(drewFrame)
    }
}

/// What `VideoView` needs from its layer (kept as a protocol so the deprecated layer class is named in one place).
protocol VideoLayer: CALayer {
    var onDraw: ((Bool) -> Void)? { get set }
    func attach(player: Player) throws
    func detach()
}

@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
extension GLVideoLayer: VideoLayer {}

/// Hosts the video layer. It never draws controls and lets every mouse event through.
final class VideoView: NSView {
    private var videoLayer: (any VideoLayer)?

    var onDraw: ((Bool) -> Void)? {
        get { videoLayer?.onDraw }
        set { videoLayer?.onDraw = newValue }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        autoresizingMask = [.width, .height]
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    @available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
    override func makeBackingLayer() -> CALayer {
        let container = CALayer()
        container.backgroundColor = Theme.background.cgColor
        let layer = GLVideoLayer()
        layer.frame = container.bounds
        container.addSublayer(layer)
        videoLayer = layer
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

    func attach(player: Player) throws {
        videoLayer?.contentsScale = window?.backingScaleFactor ?? 2
        try videoLayer?.attach(player: player)
    }

    func detach() { videoLayer?.detach() }
}
