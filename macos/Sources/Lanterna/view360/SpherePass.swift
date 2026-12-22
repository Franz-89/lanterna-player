import Foundation
import LanternaCore
import OpenGL.GL3

/// The second pass of 360 video on the Mac. The libmpv OpenGL render API uses mpv's old renderer, which
/// cannot run the core's equirect user shader, so the host projects: mpv renders the flat picture into
/// an offscreen texture at the video's size, and this pass draws it into the layer through the GLSL port
/// of `core/shaders/equirect.glsl` (same maths and parameters). Only used while the projection is 360;
/// flat video keeps its single pass. All methods need the renderer's OpenGL context current.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class SpherePass {
    /// What the shader needs besides the picture.
    struct Parameters: Equatable {
        var view: ViewState
        var stereo: StereoLayout
        var coverageH: Double
        var coverageV: Double
        /// The two lenses of a dual-fisheye picture (an Insta360 or DJI file), `nil` for other projections.
        var lenses: DualFisheye?
        /// Strip geometry of a GoPro MAX cubemap (`Eac`), `nil` for other projections.
        var eac: EacLayout? = nil
        /// The rotation the picture carries (`Projection.levelMatrix`): the camera's levelling of a dual fisheye or
        /// the pose of an equirectangular picture; `nil` without one.
        var pose: [Double]? = nil
        /// Where the middle of the picture lies on the sphere, degrees right and up (`Projection.centre`).
        var centerH = 0.0
        var centerV = 0.0
        /// Whether the horizon is levelled with the camera's motion data (the "Level horizon" setting).
        var level = true
    }

    /// Source frame size for the offscreen texture: EAC carries its two-strip pixel size in `eac`,
    /// since `MediaInfo` holds the 2:1 display shape for window sizing.
    static func sourceSize(projection: Projection, fallback: CGSize) -> CGSize {
        if let eac = projection.eac {
            return CGSize(width: Int(eac.stripWidth) * 2, height: Int(eac.height))
        }
        return fallback
    }

    /// The five distortion coefficients of a lens (k1 ... k5), zero-filled when the core sent fewer
    /// (a plain equidistant lens sends none).
    static func distortion(_ lens: FisheyeLens) -> [Double] {
        Array((lens.k + [Double](repeating: 0, count: 5)).prefix(5))
    }

    /// The rotation the shader applies before it looks the picture up: the one the file carries (camera
    /// motion data or the pose of a panorama) when levelling is on, else the identity.
    static func levelRotation(_ p: Parameters) -> [Double] {
        guard p.level, let m = p.pose, m.count == 9 else { return [1, 0, 0, 0, 1, 0, 0, 0, 1] }
        return m.map { min(max($0, -1), 1) }
    }

    var framebuffer: GLuint = 0
    var texture: GLuint = 0
    var vao: GLuint = 0
    var program: GLuint = 0
    var uniforms: [String: GLint] = [:]
    var broken = false
    /// Size of the offscreen texture (the video's size, capped at the GL limit).
    var size = (width: Int32(0), height: Int32(0))
    /// True right after the texture was (re)created: it holds no picture yet.
    var isEmpty = true
    /// Whether the texture is 16-bit float.
    var isFloat = false

    /// Makes the offscreen target ready for a video of `video` pixels, 16-bit float per channel when `float`
    /// (the HDR picture on an EDR layer), else 8-bit. Recreated only when its size or format changes.
    /// False when the pass cannot work (the caller draws the picture flat).
    func prepare(video: CGSize, float: Bool = false) -> Bool {
        guard !broken else { return false }
        if program == 0, !build() { broken = true; return false }
        var limit: GLint = 4096
        glGetIntegerv(GLenum(GL_MAX_TEXTURE_SIZE), &limit)
        let side = { (length: CGFloat) in UInt32(max(length.rounded(), 1)) }
        let fitted = textureSize(width: side(video.width), height: side(video.height), limit: UInt32(max(limit, 1)))
        let wanted = (width: Int32(fitted.width), height: Int32(fitted.height))
        if wanted != size || texture == 0 || float != isFloat { return resize(wanted, float: float) }
        return true
    }

    /// Draws the texture into the bound framebuffer (`width` x `height` pixels) as the perspective view.
    func draw(_ p: Parameters, width: Int32, height: Int32) {
        glViewport(0, 0, width, height)
        glDisable(GLenum(GL_BLEND))
        glDisable(GLenum(GL_DEPTH_TEST))
        glDisable(GLenum(GL_SCISSOR_TEST))
        glUseProgram(program)
        glActiveTexture(GLenum(GL_TEXTURE0))
        glBindTexture(GLenum(GL_TEXTURE_2D), texture)
        func set1(_ name: String, _ v: Double) { glUniform1f(uniforms[name] ?? -1, GLfloat(v)) }
        glUniform1i(uniforms["uTex"] ?? -1, 0)
        glUniform2f(uniforms["uSize"] ?? -1, GLfloat(size.width), GLfloat(size.height))
        glUniform2f(uniforms["uTarget"] ?? -1, GLfloat(width), GLfloat(height))
        set1("uYaw", p.view.yaw)
        set1("uPitch", p.view.pitch)
        set1("uRoll", p.view.roll)
        set1("uFov", p.view.fov)
        set1("uCovH", p.coverageH)
        set1("uCovV", p.coverageV)
        set1("uOffH", p.centerH)
        set1("uOffV", p.centerV)
        // Row-major rows, so the shader's `uLevel * d` is the core's `level * d`. Always set: the
        // equirectangular path turns its rays by it too (the identity without a pose).
        glUniformMatrix3fv(uniforms["uLevel"] ?? -1, 1, GLboolean(GL_TRUE), Self.levelRotation(p).map { GLfloat($0) })
        let stereo: GLint = p.stereo == .topBottom ? 1 : p.stereo == .leftRight ? 2 : 0
        glUniform1i(uniforms["uStereo"] ?? -1, stereo)
        let mode: GLint = p.eac != nil ? 2 : p.lenses != nil ? 1 : 0
        glUniform1i(uniforms["uMode"] ?? -1, mode)
        if let eac = p.eac {
            glUniform4f(uniforms["uEac"] ?? -1, GLfloat(eac.core), GLfloat(eac.margin), GLfloat(eac.overlap), GLfloat(eac.height))
        }
        if let lenses = p.lenses {
            for (name, lens) in [("uL1", lenses.first), ("uL2", lenses.second)] {
                glUniform4f(uniforms[name] ?? -1, GLfloat(lens.u), GLfloat(lens.v), GLfloat(lens.radius), GLfloat(lens.halfFov))
                glUniform3f(uniforms[name + "Turn"] ?? -1, GLfloat(lens.yaw), GLfloat(lens.pitch), GLfloat(lens.roll))
                let k = Self.distortion(lens)
                glUniform4f(uniforms[name + "K"] ?? -1, GLfloat(k[0]), GLfloat(k[1]), GLfloat(k[2]), GLfloat(k[3]))
                glUniform1f(uniforms[name + "K5"] ?? -1, GLfloat(k[4]))
            }
        }
        glBindVertexArray(vao)
        glDrawArrays(GLenum(GL_TRIANGLES), 0, 3)
        glBindVertexArray(0)
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        glUseProgram(0)
        isEmpty = false
    }

    /// Marks the texture as holding a picture (after mpv rendered into it).
    func filled() { isEmpty = false }

    /// Frees the GL objects. The context must be current.
    func free() {
        if framebuffer != 0 { glDeleteFramebuffers(1, &framebuffer) }
        if texture != 0 { glDeleteTextures(1, &texture) }
        if vao != 0 { glDeleteVertexArrays(1, &vao) }
        if program != 0 { glDeleteProgram(program) }
        framebuffer = 0; texture = 0; vao = 0; program = 0
        size = (0, 0)
        isFloat = false
    }
}

@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
extension SpherePass.Parameters {
    /// Where the player looks now, on `projection` (its `shownProjection()`).
    init(player: Player, projection: Projection, level: Bool) {
        self.init(view: player.view(), projection: projection, level: level)
    }

    /// The view `view` on `projection`.
    init(view: ViewState, projection: Projection, level: Bool) {
        self.init(
            view: view, stereo: projection.stereo, coverageH: projection.coverageH, coverageV: projection.coverageV,
            lenses: projection.lenses, eac: projection.eac, pose: projection.levelMatrix,
            centerH: projection.centre.h, centerV: projection.centre.v, level: level)
    }
}
