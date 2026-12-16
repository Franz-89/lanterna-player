import AppKit
import CMpv
import OpenGL.GL3

private let glLib = dlopen("/System/Library/Frameworks/OpenGL.framework/OpenGL", RTLD_LAZY)

/// `CAOpenGLLayer` that owns an `mpv_render_context` and draws mpv's frames into the layer's framebuffer.
/// OpenGL and CAOpenGLLayer are deprecated since macOS 10.14: every use below warns at build time.
final class GLVideoLayer: CAOpenGLLayer {
    weak var mpv: Mpv?
    /// Called on the main thread the first time the render context exists (the file can now be loaded).
    var onRenderReady: (() -> Void)?
    /// Called on the drawing (main) thread right after the first flush of a frame that carried new video.
    var onFirstFrameDrawn: (() -> Void)?
    private var lastCGL: CGLContextObj?
    private var renderCtx: OpaquePointer?
    private var firstFrameReported = false
    var fileLoaded: () -> Bool = { false }

    override init() {
        super.init()
        isAsynchronous = false
        backgroundColor = NSColor.black.cgColor
        isOpaque = true
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError() }

    override func copyCGLPixelFormat(forDisplayMask mask: UInt32) -> CGLPixelFormatObj {
        let attrs: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(UInt32(kCGLOGLPVersion_3_2_Core.rawValue)),
            kCGLPFAAccelerated, kCGLPFADoubleBuffer, kCGLPFAColorSize, CGLPixelFormatAttribute(24),
            CGLPixelFormatAttribute(0),
        ]
        var pf: CGLPixelFormatObj?
        var n: GLint = 0
        CGLChoosePixelFormat(attrs, &pf, &n)
        return pf ?? super.copyCGLPixelFormat(forDisplayMask: mask)
    }

    override func canDraw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) -> Bool { true }

    override func draw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) {
        lastCGL = ctx
        if renderCtx == nil { createRenderContext() }
        var drewNewFrame = false
        let pw = Int32(bounds.width * contentsScale), ph = Int32(bounds.height * contentsScale)
        if let rc = renderCtx, pw > 0, ph > 0 {
            let flags = mpv_render_context_update(rc)
            drewNewFrame = (flags & UInt64(MPV_RENDER_UPDATE_FRAME.rawValue)) != 0
            var fbo: GLint = 0
            glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &fbo)
            var target = mpv_opengl_fbo(fbo: Int32(fbo), w: pw, h: ph, internal_format: 0)
            var flip: Int32 = 1
            withUnsafeMutablePointer(to: &target) { tp in
                withUnsafeMutablePointer(to: &flip) { fp in
                    var params = [
                        mpv_render_param(type: MPV_RENDER_PARAM_OPENGL_FBO, data: UnsafeMutableRawPointer(tp)),
                        mpv_render_param(type: MPV_RENDER_PARAM_FLIP_Y, data: UnsafeMutableRawPointer(fp)),
                        mpv_render_param(type: MPV_RENDER_PARAM_INVALID, data: nil),
                    ]
                    mpv_render_context_render(rc, &params)
                }
            }
        } else {
            glClearColor(0, 0, 0, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
        }
        glFlush()
        if drewNewFrame, !firstFrameReported, fileLoaded() {
            firstFrameReported = true
            onFirstFrameDrawn?()
        }
        super.draw(inCGLContext: ctx, pixelFormat: pf, forLayerTime: t, displayTime: ts)
    }
    private func createRenderContext() {
        guard let mpv else { return }
        var glInit = mpv_opengl_init_params(
            get_proc_address: { _, name in name.flatMap { dlsym(glLib, $0) } },
            get_proc_address_ctx: nil)
        let api = strdup("opengl")
        defer { free(api) }
        var ctx: OpaquePointer?
        withUnsafeMutablePointer(to: &glInit) { gp in
            var params = [
                mpv_render_param(type: MPV_RENDER_PARAM_API_TYPE, data: UnsafeMutableRawPointer(api)),
                mpv_render_param(type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: UnsafeMutableRawPointer(gp)),
                mpv_render_param(type: MPV_RENDER_PARAM_INVALID, data: nil),
            ]
            let rc = mpv_render_context_create(&ctx, mpv.handle, &params)
            if rc < 0 { log("mpv_render_context_create failed: \(String(cString: mpv_error_string(rc)))") }
        }
        guard let ctx else { return }
        renderCtx = ctx
        mpv_render_context_set_update_callback(ctx, { opaque in
            let layer = Unmanaged<GLVideoLayer>.fromOpaque(opaque!).takeUnretainedValue()
            DispatchQueue.main.async { layer.setNeedsDisplay() }
        }, Unmanaged.passUnretained(self).toOpaque())
        DispatchQueue.main.async { self.onRenderReady?() }
    }

    /// Frees the render context with the GL context current (mpv requires it); call before destroying mpv.
    func shutdown() {
        guard let rc = renderCtx else { return }
        if let cgl = lastCGL { CGLSetCurrentContext(cgl) }
        mpv_render_context_set_update_callback(rc, nil, nil)
        mpv_render_context_free(rc)
        renderCtx = nil
    }
}
