import Foundation
import LanternaCore
import OpenGL.GL3

/// The live preview of the photo editor: mpv renders the picture into a texture of the edit pass of core
/// (`EditGlPass`), which draws it into the layer with the crop, the colours and the effects of the edit; the numbers
/// come from the core player. Only used while a picture is edited: before that nothing is made, and afterwards
/// everything is freed. All methods need the renderer's OpenGL context current.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class EditPassDrawer {
    /// Not owned: the renderer owns this drawer, and the bridge object does not keep the host.
    private weak var host: (any RenderHost)?
    /// Holds nothing while no picture is edited.
    let pass = EditGlPass()
    /// The framebuffer mpv draws the picture into; 0 without one.
    private(set) var framebuffer: GLuint = 0
    /// Size of the texture mpv draws into.
    private(set) var size = (width: Int32(0), height: Int32(0))
    /// The pass cannot work here (said once in the log): the picture is shown without the edit.
    private var broken = false

    /// `host` answers for the context's GL functions (the renderer).
    init(host: any RenderHost) {
        self.host = host
    }

    /// Makes the pass ready for a surface of `width` x `height` pixels, with its textures (16-bit float per channel when
    /// `float`, the HDR layer). False while no picture is edited, or when the pass cannot work: the caller draws the
    /// picture as always.
    func prepare(player: Player, width: UInt32, height: UInt32, float: Bool) -> Bool {
        guard !broken, let host else { return false }
        do {
            guard let made = try pass.prepare(
                host: host, player: player, surfaceWidth: width, surfaceHeight: height, halfFloat: float)
            else {
                forget()
                return false
            }
            accept(made)
            return true
        } catch {
            fail("\(error)")
            return false
        }
    }

    /// Draws the picture into framebuffer `target` (`width` x `height` pixels) with the edit `prepare` made ready.
    func draw(target: GLuint, width: Int32, height: Int32) {
        do { try pass.draw(target: target, width: width, height: height) } catch { Log.error("photo editor: \(error)") }
    }

    /// Frees the GL objects, if there are any. The context must be current.
    func free() {
        pass.release()
        forget()
    }

    /// Takes the framebuffer the pass has mpv draw into.
    func accept(_ made: GlOffscreen) {
        framebuffer = made.fbo
        size = (made.width, made.height)
    }

    private func forget() {
        framebuffer = 0
        size = (0, 0)
    }

    private func fail(_ message: String) {
        Log.error("photo editor: \(message)")
        free()
        broken = true
    }
}
