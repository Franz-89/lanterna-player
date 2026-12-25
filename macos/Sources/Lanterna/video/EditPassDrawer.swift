import Foundation
import LanternaCore
import OpenGL.GL3

/// The live preview of the photo editor: mpv renders the picture into a texture of ours, and this pass draws it into
/// the layer with the crop, the colours and the effects of the edit (the shader and its numbers come from the core).
/// Only used while a picture is edited: before that nothing is made, and afterwards everything is freed. All methods
/// need the renderer's OpenGL context current.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class EditPassDrawer {
    private(set) var framebuffer: GLuint = 0
    /// Size of the texture mpv draws into.
    private(set) var size = (width: Int32(0), height: Int32(0))
    private var picture: GLuint = 0
    private var curves: GLuint = 0
    private var vao: GLuint = 0
    private var program: GLuint = 0
    /// Where the shader's numbers are, by name.
    private var locations: [String: GLint] = [:]
    /// `GL_MAX_TEXTURE_SIZE`, read once when the program is built.
    private var textureLimit: GLint = 4096
    private var isFloat = false
    /// The pass cannot work here (said once in the log): the picture is shown without the edit.
    private var broken = false
    /// Remembers which curves were given to the texture above: replaced when that is freed.
    private var source = EditPassSource()

    /// The pass for a surface of `width` x `height` pixels, with its textures ready (16-bit float per channel when
    /// `float`, the HDR layer). `nil` while no picture is edited, or when the pass cannot work: the caller draws the
    /// picture as always.
    func prepare(player: Player, width: Int32, height: Int32, float: Bool) -> EditPass? {
        guard !broken else { return nil }
        guard let pass = source.pass(player: player, width: UInt32(width), height: UInt32(height)) else {
            free()
            return nil
        }
        return prepare(pass: pass, float: float)
    }

    /// The pass for the edit `pass` describes, with its textures ready; `nil` when the pass cannot work.
    func prepare(pass: EditPass, float: Bool) -> EditPass? {
        guard !broken else { return nil }
        guard program != 0 || build() else { return fail() }
        let fitted = textureSize(width: max(pass.width, 1), height: max(pass.height, 1), limit: UInt32(max(textureLimit, 1)))
        let wanted = (width: Int32(fitted.width), height: Int32(fitted.height))
        if picture == 0 || wanted != size || float != isFloat {
            guard resize(wanted, float: float) else { return fail() }
        }
        if let table = pass.curves { upload(table) }
        return pass
    }

    /// Draws the picture into the bound framebuffer (`width` x `height` pixels) with the edit.
    func draw(_ pass: EditPass, width: Int32, height: Int32) {
        glViewport(0, 0, width, height)
        glDisable(GLenum(GL_BLEND))
        glDisable(GLenum(GL_DEPTH_TEST))
        glDisable(GLenum(GL_SCISSOR_TEST))
        glUseProgram(program)
        glActiveTexture(GLenum(GL_TEXTURE1))
        glBindTexture(GLenum(GL_TEXTURE_2D), curves)
        glActiveTexture(GLenum(GL_TEXTURE0))
        glBindTexture(GLenum(GL_TEXTURE_2D), picture)
        glUniform1i(location("uTex"), 0)
        glUniform1i(location("uCurves"), 1)
        glUniform2f(location("uTarget"), GLfloat(width), GLfloat(height))
        // The layer's framebuffer has its first row at the bottom.
        glUniform1f(location("uFlip"), 0)
        for uniform in pass.uniforms { glUniform1f(location(uniform.name), GLfloat(uniform.value)) }
        glBindVertexArray(vao)
        glDrawArrays(GLenum(GL_TRIANGLES), 0, 3)
        glBindVertexArray(0)
        glActiveTexture(GLenum(GL_TEXTURE1))
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        glActiveTexture(GLenum(GL_TEXTURE0))
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        glUseProgram(0)
    }

    /// Frees the GL objects, if there are any. The context must be current.
    func free() {
        guard program != 0 else { return }
        if framebuffer != 0 { glDeleteFramebuffers(1, &framebuffer) }
        if picture != 0 { glDeleteTextures(1, &picture) }
        if curves != 0 { glDeleteTextures(1, &curves) }
        if vao != 0 { glDeleteVertexArrays(1, &vao) }
        if program != 0 { glDeleteProgram(program) }
        framebuffer = 0; picture = 0; curves = 0; vao = 0; program = 0
        size = (0, 0)
        isFloat = false
        locations = [:]
        source = EditPassSource()
    }

    private func fail() -> EditPass? {
        free()
        broken = true
        return nil
    }

    private func location(_ name: String) -> GLint {
        if let known = locations[name] { return known }
        let found = glGetUniformLocation(program, name)
        locations[name] = found
        return found
    }

    // MARK: Textures

    private func resize(_ wanted: (width: Int32, height: Int32), float: Bool) -> Bool {
        if framebuffer == 0 { glGenFramebuffers(1, &framebuffer) }
        if picture == 0 { glGenTextures(1, &picture) }
        glBindTexture(GLenum(GL_TEXTURE_2D), picture)
        if float {
            glTexImage2D(GLenum(GL_TEXTURE_2D), 0, GL_RGBA16F, wanted.width, wanted.height, 0, GLenum(GL_RGBA), GLenum(GL_HALF_FLOAT), nil)
        } else {
            glTexImage2D(GLenum(GL_TEXTURE_2D), 0, GL_RGBA8, wanted.width, wanted.height, 0, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), nil)
        }
        smoothAndClamped()
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        var previous: GLint = 0
        glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &previous)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glFramebufferTexture2D(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_TEXTURE_2D), picture, 0)
        let ok = glCheckFramebufferStatus(GLenum(GL_FRAMEBUFFER)) == GLenum(GL_FRAMEBUFFER_COMPLETE)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(previous))
        size = wanted
        isFloat = float
        if !ok { Log.error("photo editor: the offscreen framebuffer is incomplete") }
        return ok
    }

    private func upload(_ table: EditCurves) {
        if curves == 0 { glGenTextures(1, &curves) }
        glBindTexture(GLenum(GL_TEXTURE_2D), curves)
        table.pixels.withUnsafeBytes { bytes in
            glTexImage2D(
                GLenum(GL_TEXTURE_2D), 0, GL_RGBA16, GLsizei(table.width), 1, 0, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_SHORT),
                bytes.baseAddress)
        }
        smoothAndClamped()
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
    }

    private func smoothAndClamped() {
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_MIN_FILTER), GL_LINEAR)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_MAG_FILTER), GL_LINEAR)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_WRAP_S), GL_CLAMP_TO_EDGE)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_WRAP_T), GL_CLAMP_TO_EDGE)
    }

    // MARK: Program

    private func build() -> Bool {
        guard let vertex = compile(GLenum(GL_VERTEX_SHADER), SpherePass.vertexSource) else { return false }
        guard let fragment = compile(GLenum(GL_FRAGMENT_SHADER), editPassShader()) else {
            glDeleteShader(vertex)
            return false
        }
        let linked = glCreateProgram()
        glAttachShader(linked, vertex)
        glAttachShader(linked, fragment)
        glLinkProgram(linked)
        glDeleteShader(vertex)
        glDeleteShader(fragment)
        var status: GLint = 0
        glGetProgramiv(linked, GLenum(GL_LINK_STATUS), &status)
        guard status == GL_TRUE else {
            Log.error("photo editor: shader link failed: \(log(linked, program: true))")
            glDeleteProgram(linked)
            return false
        }
        program = linked
        var limit: GLint = 4096
        glGetIntegerv(GLenum(GL_MAX_TEXTURE_SIZE), &limit)
        textureLimit = limit
        glGenVertexArrays(1, &vao)
        return true
    }

    private func compile(_ kind: GLenum, _ text: String) -> GLuint? {
        let shader = glCreateShader(kind)
        text.withCString { characters in
            var pointer: UnsafePointer<GLchar>? = characters
            glShaderSource(shader, 1, &pointer, nil)
        }
        glCompileShader(shader)
        var status: GLint = 0
        glGetShaderiv(shader, GLenum(GL_COMPILE_STATUS), &status)
        guard status == GL_TRUE else {
            Log.error("photo editor: shader compile failed: \(log(shader, program: false))")
            glDeleteShader(shader)
            return nil
        }
        return shader
    }

    private func log(_ object: GLuint, program: Bool) -> String {
        var length: GLint = 0
        if program {
            glGetProgramiv(object, GLenum(GL_INFO_LOG_LENGTH), &length)
        } else {
            glGetShaderiv(object, GLenum(GL_INFO_LOG_LENGTH), &length)
        }
        var buffer = [GLchar](repeating: 0, count: Int(max(length, 1)))
        if program {
            glGetProgramInfoLog(object, length, nil, &buffer)
        } else {
            glGetShaderInfoLog(object, length, nil, &buffer)
        }
        return String(cString: buffer)
    }
}
