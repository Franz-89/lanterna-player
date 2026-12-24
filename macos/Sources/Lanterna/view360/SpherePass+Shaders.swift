import Foundation
import LanternaCore
import OpenGL.GL3

extension SpherePass {
    // MARK: Shaders

    static let vertexSource = """
        #version 150
        void main() {
            vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
            gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
        }
        """

    /// The projection shader of core (`sphere_fragment_shader`, GLSL 150 for the core profile of the layer's
    /// context): the one text of the maths the three apps share. Its uniforms are set in `render`.
    /// `pos` has its origin at the top left of the output.
    static let fragmentSource = sphereFragmentShader()
}
