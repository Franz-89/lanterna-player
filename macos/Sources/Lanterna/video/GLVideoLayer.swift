import AppKit
import LanternaCore
import OpenGL.GL3

/// `CAOpenGLLayer` that draws mpv's frames into the renderer's OpenGL context: it asks the player to
/// render into the layer's framebuffer.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class GLVideoLayer: CAOpenGLLayer {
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
        // A held layer keeps its last picture, stretched to its bounds if the window is resized meanwhile.
        guard renderer.keepsPicture(of: self) else { return true }
        renderer.drawUnseen()
        return false
    }

    override func draw(inCGLContext ctx: CGLContextObj, pixelFormat pf: CGLPixelFormatObj, forLayerTime t: CFTimeInterval, displayTime ts: UnsafePointer<CVTimeStamp>?) {
        let width = Int32(bounds.width * contentsScale)
        let height = Int32(bounds.height * contentsScale)
        var drewFrame = false
        if let player = renderer.player, width > 0, height > 0, !renderer.awaitsOutput {
            var framebuffer: GLint = 0
            glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &framebuffer)
            if renderer.drawModel(player: player, framebuffer: framebuffer, width: width, height: height) {
                // A 3D model: no mpv frame, no colour check, no 360 pass. The renderer leaves its own state saved.
                glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
                glFlush()
                super.draw(inCGLContext: ctx, pixelFormat: pf, forLayerTime: t, displayTime: ts)
                onDraw?(false)
                return
            }
            // Only a sphere comes back as a record: a flat video is a plain "nothing".
            let projection = player.shownSphere()
            let newFrame = renderer.takeFrameReady()
            // A new file's colours are being checked, or its output is switching.
            let pending = renderer.colourPending
            // A frame consumed during the check was not shown: render it (mpv redraws it) now.
            let afterCheck = !pending && renderer.renderAfterCheck
            if !pending { renderer.renderAfterCheck = false }
            let fallbackSize = renderer.videoSize == .zero ? CGSize(width: Int(width), height: Int(height)) : renderer.videoSize
            if let projection, projection.isSphere, renderer.sphere.prepare(projection: projection, video: fallbackSize, target: (width, height), float: edr) {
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
                    pass.draw(view: player.view(), projection: projection, level: renderer.levelHorizon, target: GLuint(framebuffer), width: width, height: height)
                }
            } else if renderer.edit.prepare(player: player, width: UInt32(width), height: UInt32(height), float: edr) {
                // The photo editor: mpv renders the picture into the offscreen texture, and the layer shows it with
                // the changes. mpv redraws its last frame when there is no new one, as below.
                let pass = renderer.edit
                let result = try? player.renderFrame(fbo: GLint(pass.framebuffer), width: pass.size.width, height: pass.size.height, flipY: false)
                drewFrame = result ?? false || (afterCheck && result != nil)
                glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(framebuffer))
                if result == nil {
                    glClearColor(0, 0, 0, 1)
                    glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
                } else {
                    pass.draw(target: GLuint(framebuffer), width: width, height: height)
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

@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
extension GLVideoLayer: VideoLayer {}
