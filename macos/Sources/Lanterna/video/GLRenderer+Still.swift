import AppKit
import LanternaCore
import OpenGL.GL3

/// Screenshots the app draws itself (`RenderHost.saveStill` in the core): the 360 view and the whole frame with
/// the log colours, which mpv's own capture does not hold. The picture is drawn on the main thread into a
/// framebuffer of its own, between two draws of the layer; reading it back and nothing else happens there, the
/// PNG is written on the thread that asked.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
extension GLRenderer {
    /// Longest wait for the main thread: it takes that long only when the app hangs.
    private static let patience: TimeInterval = 10

    /// What the main thread hands back.
    private final class Answer: @unchecked Sendable {
        let ready = DispatchSemaphore(value: 0)
        /// Written before `ready` is signalled, read after.
        var picture: StillPicture?
    }

    func saveStill(still: Still, path: String) -> Bool {
        let answer = Answer()
        DispatchQueue.main.async { [weak self] in
            answer.picture = self?.drawStill(still)
            answer.ready.signal()
        }
        let deadline = Date(timeIntervalSinceNow: Self.patience)
        while answer.ready.wait(timeout: .now() + 0.05) == .timedOut {
            // Without a player the renderer is detached (the app quits): nobody draws the picture any more.
            guard player != nil, Date() < deadline else {
                Log.error("screenshot: the video is not drawn any more")
                return false
            }
        }
        return answer.picture?.write(to: path) ?? false
    }

    /// Main thread: draws `still` and reads it back; the layer then draws its own picture again.
    func drawStill(_ still: Still) -> StillPicture? {
        guard let player, let context else { return nil }
        let previous = CGLGetCurrentContext()
        defer {
            CGLSetCurrentContext(previous)
            layer?.setNeedsDisplay()
        }
        CGLSetCurrentContext(context)
        do { return try draw(still, player: player) } catch {
            Log.error("screenshot: \(error)")
            return nil
        }
    }

    private func draw(_ still: Still, player: Player) throws -> StillPicture? {
        var limit: GLint = 4096
        glGetIntegerv(GLenum(GL_MAX_TEXTURE_SIZE), &limit)
        var size = surfaceSize
        if case .frame(let width, let height) = still { size = TextureSize(width: width, height: height) }
        guard size.width > 0, size.height > 0 else { return nil }
        size = textureSize(width: size.width, height: size.height, limit: UInt32(max(limit, 1)))
        let (width, height) = (Int32(size.width), Int32(size.height))
        return try offscreen(width: width, height: height) { framebuffer in
            let projection = player.shownProjection()
            let fallback = videoSize == .zero ? CGSize(width: Int(width), height: Int(height)) : videoSize
            let source = SpherePass.sourceSize(projection: projection, fallback: fallback)
            // A sphere the pass cannot draw is flat on screen too.
            guard still == .view, projection.isSphere, sphere.prepare(video: source, float: sphere.isFloat) else {
                try player.renderStill(still: still, fbo: GLint(framebuffer), width: width, height: height)
                return .topDown
            }
            // The pass's texture then holds a picture without subtitles, in SDR colours: not one for the layer.
            defer { sphere.isEmpty = true }
            try player.renderStill(still: still, fbo: GLint(sphere.framebuffer), width: sphere.size.width, height: sphere.size.height)
            glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
            sphere.draw(SpherePass.Parameters(player: player, projection: projection, level: levelHorizon), width: width, height: height)
            return .bottomUp
        }
    }

    /// The layer in device pixels, as its own draw computes it.
    private var surfaceSize: TextureSize {
        guard let layer else { return TextureSize(width: 0, height: 0) }
        let side = { (length: CGFloat) in UInt32(max(length * layer.contentsScale, 0)) }
        return TextureSize(width: side(layer.bounds.width), height: side(layer.bounds.height))
    }

    private enum Rows { case topDown, bottomUp }

    /// Runs `draw` on a new 8-bit framebuffer and returns what it drew.
    private func offscreen(width: Int32, height: Int32, draw: (GLuint) throws -> Rows) throws -> StillPicture? {
        var framebuffer: GLuint = 0, texture: GLuint = 0, before: GLint = 0
        glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &before)
        glGenTextures(1, &texture)
        glBindTexture(GLenum(GL_TEXTURE_2D), texture)
        glTexImage2D(GLenum(GL_TEXTURE_2D), 0, GL_RGBA8, width, height, 0, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), nil)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_MIN_FILTER), GL_NEAREST)
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        glGenFramebuffers(1, &framebuffer)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glFramebufferTexture2D(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_TEXTURE_2D), texture, 0)
        defer {
            glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(before))
            glDeleteFramebuffers(1, &framebuffer)
            glDeleteTextures(1, &texture)
        }
        guard glCheckFramebufferStatus(GLenum(GL_FRAMEBUFFER)) == GLenum(GL_FRAMEBUFFER_COMPLETE) else {
            Log.error("screenshot: no framebuffer of \(width)x\(height)")
            return nil
        }
        let rows = try draw(framebuffer)
        var picture = StillPicture(width: Int(width), height: Int(height), pixels: Data(count: Int(width) * Int(height) * 4))
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        picture.pixels.withUnsafeMutableBytes {
            glReadPixels(0, 0, width, height, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), $0.baseAddress)
        }
        if rows == .bottomUp { picture.flip() }
        return picture
    }
}
