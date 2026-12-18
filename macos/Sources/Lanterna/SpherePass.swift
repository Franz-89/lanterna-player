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
        /// The two lenses of a dual-fisheye picture (an Insta360 or DJI file), `nil` for an equirectangular one.
        var lenses: DualFisheye?
        /// Whether the horizon is levelled with the camera's motion data (the "Level horizon" setting).
        var level = true
    }

    /// The rotation the shader applies before it looks the lenses up: the camera's own when the file has
    /// motion data and levelling is on, else the identity (`DualFisheye::level` in the core).
    /// The five distortion coefficients of a lens (k1 ... k5), zero-filled when the core sent fewer
    /// (a plain equidistant lens sends none).
    static func distortion(_ lens: FisheyeLens) -> [Double] {
        Array((lens.k + [Double](repeating: 0, count: 5)).prefix(5))
    }

    static func levelRotation(_ p: Parameters) -> [Double] {
        guard p.level, let m = p.lenses?.level, m.count == 9 else { return [1, 0, 0, 0, 1, 0, 0, 0, 1] }
        return m.map { min(max($0, -1), 1) }
    }

    private(set) var framebuffer: GLuint = 0
    private var texture: GLuint = 0
    private var vao: GLuint = 0
    private var program: GLuint = 0
    private var uniforms: [String: GLint] = [:]
    private var broken = false
    /// Size of the offscreen texture (the video's size, capped at the GL limit).
    private(set) var size = (width: Int32(0), height: Int32(0))
    /// True right after the texture was (re)created: it holds no picture yet.
    private(set) var isEmpty = true
    /// Whether the texture is 16-bit float.
    private(set) var isFloat = false

    /// The texture size for a video of `video` pixels: the video's size, shrunk to fit `limit`.
    static func textureSize(video: CGSize, limit: Int32) -> (width: Int32, height: Int32) {
        let w = max(Int32(video.width.rounded()), 1), h = max(Int32(video.height.rounded()), 1)
        let cap = max(limit, 1)
        guard w > cap || h > cap else { return (w, h) }
        let k = Double(cap) / Double(max(w, h))
        return (max(Int32((Double(w) * k).rounded()), 1), max(Int32((Double(h) * k).rounded()), 1))
    }

    /// Makes the offscreen target ready for a video of `video` pixels, 16-bit float per channel when `float`
    /// (the HDR picture on an EDR layer), else 8-bit. Recreated only when its size or format changes.
    /// False when the pass cannot work (the caller draws the picture flat).
    func prepare(video: CGSize, float: Bool = false) -> Bool {
        guard !broken else { return false }
        if program == 0, !build() { broken = true; return false }
        var limit: GLint = 4096
        glGetIntegerv(GLenum(GL_MAX_TEXTURE_SIZE), &limit)
        let wanted = Self.textureSize(video: video, limit: limit)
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
        let stereo: GLint = p.stereo == .topBottom ? 1 : p.stereo == .leftRight ? 2 : 0
        glUniform1i(uniforms["uStereo"] ?? -1, stereo)
        glUniform1i(uniforms["uMode"] ?? -1, p.lenses == nil ? 0 : 1)
        if let lenses = p.lenses {
            for (name, lens) in [("uL1", lenses.first), ("uL2", lenses.second)] {
                glUniform4f(uniforms[name] ?? -1, GLfloat(lens.u), GLfloat(lens.v), GLfloat(lens.radius), GLfloat(lens.halfFov))
                glUniform3f(uniforms[name + "Turn"] ?? -1, GLfloat(lens.yaw), GLfloat(lens.pitch), GLfloat(lens.roll))
                let k = Self.distortion(lens)
                glUniform4f(uniforms[name + "K"] ?? -1, GLfloat(k[0]), GLfloat(k[1]), GLfloat(k[2]), GLfloat(k[3]))
                glUniform1f(uniforms[name + "K5"] ?? -1, GLfloat(k[4]))
            }
            // Row-major rows, so the shader's `uLevel * d` is the core's `level * d`.
            glUniformMatrix3fv(uniforms["uLevel"] ?? -1, 1, GLboolean(GL_TRUE), Self.levelRotation(p).map { GLfloat($0) })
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

    // MARK: GL objects

    private func resize(_ wanted: (width: Int32, height: Int32), float: Bool) -> Bool {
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

    private func build() -> Bool {
        guard let vs = compile(GLenum(GL_VERTEX_SHADER), Self.vertexSource),
            let fs = compile(GLenum(GL_FRAGMENT_SHADER), Self.fragmentSource)
        else { return false }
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
        for name in ["uTex", "uSize", "uTarget", "uYaw", "uPitch", "uRoll", "uFov", "uCovH", "uCovV", "uStereo", "uMode", "uL1", "uL1Turn", "uL2", "uL2Turn", "uL1K", "uL2K", "uL1K5", "uL2K5", "uLevel"] {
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

    // MARK: Shaders

    private static let vertexSource = """
        #version 150
        void main() {
            vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
            gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
        }
        """

    /// `core/shaders/equirect.glsl` for the core profile of the layer's context (OpenGL 3.2, GLSL 150): the
    /// same ray construction, coverage, stereo (first eye) and filtering (Catmull-Rom when magnified,
    /// an n x n ray grid when minified). `pos` has its origin at the top left of the output.
    private static let fragmentSource = """
        #version 150
        uniform sampler2D uTex;
        uniform vec2 uSize;
        uniform vec2 uTarget;
        uniform float uYaw, uPitch, uRoll, uFov, uCovH, uCovV;
        uniform int uStereo;
        uniform int uMode;
        uniform vec4 uL1, uL2;          // lens centre u, v; radius (fraction of the frame height); half field of view
        uniform vec3 uL1Turn, uL2Turn;  // lens yaw, pitch, roll
        uniform vec4 uL1K, uL2K;        // lens distortion k1..k4
        uniform float uL1K5, uL2K5;     // lens distortion k5
        uniform mat3 uLevel;
        out vec4 fragColor;

        const float PI = 3.14159265358979;

        vec2 eye_scale() { return vec2(uStereo == 2 ? 0.5 : 1.0, uStereo == 1 ? 0.5 : 1.0); }

        vec3 ray(vec2 pos, float aspect) {
            float th = tan(radians(uFov) * 0.5);
            vec2 c = (pos - 0.5) * 2.0;
            vec3 d = vec3(c.x * th, -c.y * th / aspect, 1.0);
            float r = radians(uRoll), cr = cos(r), sr = sin(r);
            d.xy = vec2(cr * d.x + sr * d.y, -sr * d.x + cr * d.y);
            float p = radians(uPitch), cp = cos(p), sp = sin(p);
            d.yz = vec2(cp * d.y + sp * d.z, -sp * d.y + cp * d.z);
            float y = radians(uYaw), cy = cos(y), sy = sin(y);
            d.xz = vec2(cy * d.x + sy * d.z, -sy * d.x + cy * d.z);
            return normalize(d);
        }

        vec3 to_uv(vec3 d) {
            float lon = atan(d.x, d.z);
            float lat = asin(clamp(d.y, -1.0, 1.0));
            vec2 uv = vec2(0.5 + lon / radians(uCovH), 0.5 - lat / radians(uCovV));
            float inside = (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) ? 1.0 : -1.0;
            return vec3(uv, inside);
        }

        // uv has its origin at the top left of the picture, which is also v = 0 of the offscreen texture
        // (mpv renders into it without flipping).
        vec4 tex(vec2 uv) { return texture(uTex, uv); }

        vec4 fetch(vec2 uv) {
            vec2 es = eye_scale();
            uv.x = (uCovH >= 359.9) ? fract(uv.x) : clamp(uv.x, 0.0, 1.0);
            vec2 lo = 0.5 / uSize / es, hi = vec2(1.0) - lo;
            uv = clamp(uv, lo, hi) * es;
            return tex(uv);
        }

        vec4 fetch_cubic(vec2 uv) {
            vec2 es = eye_scale();
            vec2 size = uSize * es;
            vec2 sp = uv * size;
            vec2 t1 = floor(sp - 0.5) + 0.5;
            vec2 f = sp - t1;
            vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
            vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
            vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
            vec2 w3 = f * f * (-0.5 + 0.5 * f);
            vec2 w12 = w1 + w2;
            vec2 t12 = t1 + w2 / w12;
            vec2 t0 = (t1 - 1.0) / size, t3 = (t1 + 2.0) / size;
            t12 /= size;
            vec4 c = fetch(vec2(t12.x, t0.y)) * (w12.x * w0.y)
                   + fetch(vec2(t0.x, t12.y)) * (w0.x * w12.y)
                   + fetch(vec2(t12.x, t12.y)) * (w12.x * w12.y)
                   + fetch(vec2(t3.x, t12.y)) * (w3.x * w12.y)
                   + fetch(vec2(t12.x, t3.y)) * (w12.x * w3.y);
            float wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
            return max(c / wsum, 0.0);
        }


        // ---- dual fisheye (uMode 1): the port of eq_mode 1 of core/shaders/equirect.glsl ----

        vec3 level(vec3 d) { return uLevel * d; }

        vec3 to_lens(vec3 d, vec3 turn) {
            float y = radians(turn.x), cy = cos(y), sy = sin(y);
            d.xz = vec2(cy * d.x - sy * d.z, sy * d.x + cy * d.z);
            float p = radians(turn.y), cp = cos(p), sp = sin(p);
            d.yz = vec2(cp * d.y - sp * d.z, sp * d.y + cp * d.z);
            float r = radians(turn.z), cr = cos(r), sr = sin(r);
            d.xy = vec2(cr * d.x - sr * d.y, sr * d.x + cr * d.y);
            return d;
        }

        vec4 fetch_rect(vec2 uv, vec2 lo, vec2 hi) {
            vec2 m = 0.5 / uSize;
            return tex(clamp(uv, lo + m, hi - m));
        }

        vec4 fetch_cubic_rect(vec2 uv, vec2 lo, vec2 hi) {
            vec2 size = uSize;
            vec2 sp = uv * size;
            vec2 t1 = floor(sp - 0.5) + 0.5;
            vec2 f = sp - t1;
            vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
            vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
            vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
            vec2 w3 = f * f * (-0.5 + 0.5 * f);
            vec2 w12 = w1 + w2;
            vec2 t12 = (t1 + w2 / w12) / size;
            vec2 t0 = (t1 - 1.0) / size, t3 = (t1 + 2.0) / size;
            vec4 c = fetch_rect(vec2(t12.x, t0.y), lo, hi) * (w12.x * w0.y)
                   + fetch_rect(vec2(t0.x, t12.y), lo, hi) * (w0.x * w12.y)
                   + fetch_rect(vec2(t12.x, t12.y), lo, hi) * (w12.x * w12.y)
                   + fetch_rect(vec2(t3.x, t12.y), lo, hi) * (w3.x * w12.y)
                   + fetch_rect(vec2(t12.x, t3.y), lo, hi) * (w12.x * w3.y);
            float wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
            return max(c / wsum, 0.0);
        }

        // xy = texture position, z = blend weight (0 = not seen), w = source texels per radian.
        vec4 lens_uv(vec3 d, vec4 lens, vec3 turn, vec4 ka, float k5) {
            vec3 q = to_lens(d, turn);
            float l = length(q.xy);
            float th = atan(l, q.z);
            float hfov = lens.w;
            float hf = radians(hfov);
            if (th >= hf) return vec4(0.0);
            float t2 = th * th;
            float td = th * (1.0 + t2 * (ka.x + t2 * (ka.y + t2 * (ka.z + t2 * (ka.w + t2 * k5)))));
            float rho = lens.z * td / hf * uSize.y;
            vec2 dir = l > 1e-7 ? vec2(q.x, -q.y) / l : vec2(0.0);
            vec2 uv = lens.xy + dir * rho / uSize;
            float ramp = max(2.0 * (hfov - 90.0), 1.0);
            float w = smoothstep(0.0, ramp, hfov - degrees(th));
            float tpr = lens.z * uSize.y / hf * max(1.0, th / max(sin(th), 1e-3));
            return vec4(uv, w, tpr);
        }

        vec4 dual_blend(vec4 a, vec4 b, bool cubic) {
            float wsum = a.z + b.z;
            if (wsum <= 0.0) return vec4(0.0, 0.0, 0.0, 1.0);
            vec4 c = vec4(0.0);
            if (a.z > 0.0) {
                vec2 lo = vec2(0.0), hi = vec2(0.5, 1.0);
                c += (cubic ? fetch_cubic_rect(a.xy, lo, hi) : fetch_rect(a.xy, lo, hi)) * a.z;
            }
            if (b.z > 0.0) {
                vec2 lo = vec2(0.5, 0.0), hi = vec2(1.0);
                c += (cubic ? fetch_cubic_rect(b.xy, lo, hi) : fetch_rect(b.xy, lo, hi)) * b.z;
            }
            return vec4(c.rgb / wsum, 1.0);
        }

        vec4 dual_sample(vec3 d) {
            return dual_blend(lens_uv(d, uL1, uL1Turn, uL1K, uL1K5), lens_uv(d, uL2, uL2Turn, uL2K, uL2K5), false);
        }

        vec4 hook_dual(vec2 pos, vec2 px, float aspect) {
            vec3 r0 = ray(pos, aspect);
            float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                            acos(clamp(dot(r0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
            vec3 d0 = level(r0);
            vec4 a = lens_uv(d0, uL1, uL1Turn, uL1K, uL1K5), b = lens_uv(d0, uL2, uL2Turn, uL2K, uL2K5);
            float s = ang * max(a.z > 0.0 ? a.w : 0.0, b.z > 0.0 ? b.w : 0.0);
            if (s <= 1.0) return dual_blend(a, b, true);
            int n = int(clamp(ceil(s), 2.0, 4.0));
            vec4 sum = vec4(0.0);
            for (int j = 0; j < n; j++) {
                for (int i = 0; i < n; i++) {
                    vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
                    sum += dual_sample(level(ray(pos + o * px, aspect)));
                }
            }
            return vec4(sum.rgb / float(n * n), 1.0);
        }

        void main() {
            vec2 ts = uTarget;
            float aspect = ts.x / ts.y;
            vec2 pos = vec2(gl_FragCoord.x / ts.x, 1.0 - gl_FragCoord.y / ts.y);
            vec2 px = 1.0 / ts;
            if (uMode == 1) { fragColor = vec4(hook_dual(pos, px, aspect).rgb, 1.0); return; }

            vec3 d0 = ray(pos, aspect);
            float ang = max(acos(clamp(dot(d0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),
                            acos(clamp(dot(d0, ray(pos + vec2(0.0, px.y), aspect)), -1.0, 1.0)));
            vec2 es = eye_scale();
            vec2 texels = uSize * es;
            float su = ang * (texels.x / radians(uCovH)) / max(sqrt(1.0 - d0.y * d0.y), 0.05);
            float sv = ang * (texels.y / radians(uCovV));
            float s = max(su, sv);

            vec3 uvi = to_uv(d0);
            if (s <= 1.0) {
                if (uvi.z < 0.0) { fragColor = vec4(0.0, 0.0, 0.0, 1.0); return; }
                fragColor = vec4(fetch_cubic(uvi.xy).rgb, 1.0);
                return;
            }
            int n = int(clamp(ceil(s), 2.0, 4.0));
            vec4 sum = vec4(0.0);
            float cnt = 0.0;
            for (int j = 0; j < n; j++) {
                for (int i = 0; i < n; i++) {
                    vec2 o = (vec2(float(i), float(j)) + 0.5) / float(n) - 0.5;
                    vec3 uv = to_uv(ray(pos + o * px, aspect));
                    if (uv.z > 0.0) sum += fetch(uv.xy);
                    cnt += 1.0;
                }
            }
            fragColor = vec4(sum.rgb / cnt, 1.0);
        }
        """
}
