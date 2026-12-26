import Foundation
import LanternaCore
import OpenGL.GL3

/// The second pass of 360 video on the Mac. The libmpv OpenGL render API uses mpv's old renderer, which
/// cannot run the core's mpv user shader, so the host projects: mpv renders the flat picture into
/// an offscreen texture at the video's size, and the sphere pass of core (`SphereGlPass`) draws it into the target through
/// the projection shader. Only used while the projection is 360; flat video keeps its single pass. All methods need the
/// renderer's OpenGL context current. The bridge object is made on the first `prepare`.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class SpherePass {
    /// Not owned: the renderer owns this pass, and the bridge object does not keep the host after it is made.
    private weak var host: (any RenderHost)?
    private var pass: SphereGlPass?

    /// The framebuffer mpv draws the flat picture into; 0 without one.
    private(set) var framebuffer: GLuint = 0
    /// Size of the offscreen texture (the video's size, capped at the GL limit).
    private(set) var size = (width: Int32(0), height: Int32(0))
    /// Whether the texture is 16-bit float.
    private(set) var isFloat = false
    /// True right after the texture was (re)created: it holds no picture yet.
    var isEmpty = true
    /// The pass cannot work here (said once in the log): the picture is drawn flat for the rest of the session.
    private(set) var broken = false

    /// `host` answers for the context's GL functions (the renderer).
    init(host: any RenderHost) {
        self.host = host
    }

    /// Makes the offscreen target ready for a video of `video` pixels (the target's size when that is unknown) shown on a
    /// target of `target` pixels, 16-bit float per channel when `float` (the HDR picture on an EDR layer), else 8-bit.
    /// Remade only when its size or format changes. False when the pass cannot work (the caller draws the picture flat).
    func prepare(projection: Projection, video: CGSize, target: (width: Int32, height: Int32), float: Bool = false) -> Bool {
        guard !broken else { return false }
        if pass == nil {
            guard let host else { return fail("no renderer") }
            do { pass = try SphereGlPass(host: host) } catch { return fail("\(error)") }
        }
        guard let pass else { return false }
        let side = { (length: CGFloat) in UInt32(max(length.rounded(), 0)) }
        do {
            let made = try pass.prepare(
                projection: projection, videoWidth: side(video.width), videoHeight: side(video.height),
                targetWidth: target.width, targetHeight: target.height, halfFloat: float)
            let changed = (width: made.width, height: made.height)
            if changed != size || float != isFloat || framebuffer == 0 { isEmpty = true }
            framebuffer = made.fbo
            size = changed
            isFloat = float
            return true
        } catch {
            return fail("\(error)")
        }
    }

    /// Draws the texture as the perspective view `view` of `projection` into framebuffer `target` (`width` x `height`
    /// pixels), levelled when `level`.
    func draw(view: ViewState, projection: Projection, level: Bool, target: GLuint, width: Int32, height: Int32) {
        do {
            try pass?.draw(view: view, projection: projection, level: level, target: target, width: width, height: height)
            isEmpty = false
        } catch {
            Log.error("360: \(error)")
        }
    }

    /// Marks the texture as holding a picture (after mpv rendered into it).
    func filled() { isEmpty = false }

    /// Frees the GL objects. The context must be current.
    func free() {
        pass?.release()
        pass = nil
        framebuffer = 0
        size = (0, 0)
        isFloat = false
    }

    private func fail(_ message: String) -> Bool {
        Log.error("360: \(message)")
        broken = true
        return false
    }
}
