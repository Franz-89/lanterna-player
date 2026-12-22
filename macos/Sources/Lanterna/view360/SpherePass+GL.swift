import Foundation
import LanternaCore
import OpenGL.GL3

extension SpherePass {
    // MARK: GL objects

    func resize(_ wanted: (width: Int32, height: Int32), float: Bool) -> Bool {
        if framebuffer == 0 { glGenFramebuffers(1, &framebuffer) }
        if texture == 0 { glGenTextures(1, &texture) }
        glBindTexture(GLenum(GL_TEXTURE_2D), texture)
        if float {
            glTexImage2D(GLenum(GL_TEXTURE_2D), 0, GL_RGBA16F, wanted.width, wanted.height, 0, GLenum(GL_RGBA), GLenum(GL_HALF_FLOAT), nil)
        } else {
            glTexImage2D(GLenum(GL_TEXTURE_2D), 0, GL_RGBA8, wanted.width, wanted.height, 0, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), nil)
        }
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_MIN_FILTER), GL_LINEAR)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_MAG_FILTER), GL_LINEAR)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_WRAP_S), GL_CLAMP_TO_EDGE)
        glTexParameteri(GLenum(GL_TEXTURE_2D), GLenum(GL_TEXTURE_WRAP_T), GL_CLAMP_TO_EDGE)
        glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        var previous: GLint = 0
        glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &previous)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glFramebufferTexture2D(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_TEXTURE_2D), texture, 0)
        let ok = glCheckFramebufferStatus(GLenum(GL_FRAMEBUFFER)) == GLenum(GL_FRAMEBUFFER_COMPLETE)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(previous))
        size = wanted
        isFloat = float
        isEmpty = true
        if !ok { Log.error("360: the offscreen framebuffer is incomplete"); broken = true }
        return ok
    }

    func build() -> Bool {
        guard let vs = compile(GLenum(GL_VERTEX_SHADER), Self.vertexSource) else { return false }
        guard let fs = compile(GLenum(GL_FRAGMENT_SHADER), Self.fragmentSource) else {
            glDeleteShader(vs)
            return false
        }
        let prog = glCreateProgram()
        glAttachShader(prog, vs)
        glAttachShader(prog, fs)
        glLinkProgram(prog)
        glDeleteShader(vs)
        glDeleteShader(fs)
        var status: GLint = 0
        glGetProgramiv(prog, GLenum(GL_LINK_STATUS), &status)
        guard status == GL_TRUE else {
            Log.error("360: shader link failed: \(log(prog, program: true))")
            glDeleteProgram(prog)
            return false
        }
        program = prog
        for name in ["uTex", "uSize", "uTarget", "uYaw", "uPitch", "uRoll", "uFov", "uCovH", "uCovV", "uOffH", "uOffV", "uStereo", "uMode", "uL1", "uL1Turn", "uL2", "uL2Turn", "uL1K", "uL2K", "uL1K5", "uL2K5", "uLevel", "uEac"] {
            uniforms[name] = glGetUniformLocation(prog, name)
        }
        glGenVertexArrays(1, &vao)
        return true
    }

    private func compile(_ kind: GLenum, _ source: String) -> GLuint? {
        let shader = glCreateShader(kind)
        source.withCString { text in
            var pointer: UnsafePointer<GLchar>? = text
            glShaderSource(shader, 1, &pointer, nil)
        }
        glCompileShader(shader)
        var status: GLint = 0
        glGetShaderiv(shader, GLenum(GL_COMPILE_STATUS), &status)
        guard status == GL_TRUE else {
            Log.error("360: shader compile failed: \(log(shader, program: false))")
            glDeleteShader(shader)
            return nil
        }
        return shader
    }

    private func log(_ object: GLuint, program: Bool) -> String {
        var length: GLint = 0
        if program { glGetProgramiv(object, GLenum(GL_INFO_LOG_LENGTH), &length) } else { glGetShaderiv(object, GLenum(GL_INFO_LOG_LENGTH), &length) }
        var buffer = [GLchar](repeating: 0, count: Int(max(length, 1)))
        if program { glGetProgramInfoLog(object, length, nil, &buffer) } else { glGetShaderInfoLog(object, length, nil, &buffer) }
        return String(cString: buffer)
    }
}
