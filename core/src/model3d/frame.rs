//! What a renderer needs to draw one picture of the open model. The engine fills it, the renderers
//! (OpenGL in core, Direct3D in the Windows app) only read it: no camera or light rule lives in them.

use super::math::Mat4;

/// The colour behind the model, sRGB: dark like the rest of the player, but not black, so that dark
/// models keep an outline.
pub const BACKGROUND: [f32; 3] = [0.105, 0.105, 0.118];

/// One picture of the open model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelFrame {
    /// World to view, column-major.
    pub view: Mat4,
    /// View to clip, column-major, in the depth range the renderer asked for.
    pub projection: Mat4,
    /// Position of the eye in the world.
    pub eye: [f32; 3],
    /// Unit vector from the model towards the main light, in the world. It follows the camera, so the
    /// side in view is never dark.
    pub light: [f32; 3],
    /// Draw the edges of the triangles instead of their faces.
    pub wireframe: bool,
}
