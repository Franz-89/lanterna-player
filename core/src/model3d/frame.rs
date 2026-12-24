//! What a renderer needs to draw one picture of the open model. The engine fills it, the renderers
//! (OpenGL in core, Direct3D in the Windows app) only read it: no camera or light rule lives in them.

use super::layers::ModelLayers;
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
    /// The layers of the look that are drawn. A renderer draws what the frame says and the engine
    /// fills it: a layer the file does not have is on here, so the picture is the plain one.
    pub layers: ModelLayers,
    /// The most points of a cloud this picture draws: a prefix of its even order while the camera
    /// moves (a drag, coasting, a zoom step, an animation), `usize::MAX` (all of them) at rest.
    pub point_budget: usize,
}

/// The light stands over the viewer's shoulder: along the way back to the eye, a little up and to the left.
const LIGHT_UP: f64 = 0.5;
const LIGHT_LEFT: f64 = 0.4;

/// The unit vector from the model to the light for a camera with view matrix `view` (the `light` of
/// [`ModelFrame`]). The open model and the still picture of a file use this one rule.
pub fn light_for_view(view: &Mat4) -> [f32; 3] {
    // The rows of the rotation part (column-major): screen right, screen up and the way back to the eye.
    let row = |r: usize| {
        [
            f64::from(view[r]),
            f64::from(view[4 + r]),
            f64::from(view[8 + r]),
        ]
    };
    let (right, up, back) = (row(0), row(1), row(2));
    let v: [f64; 3] = std::array::from_fn(|k| back[k] + LIGHT_UP * up[k] - LIGHT_LEFT * right[k]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 && len.is_finite() {
        [
            (v[0] / len) as f32,
            (v[1] / len) as f32,
            (v[2] / len) as f32,
        ]
    } else {
        [0.0, 0.0, 1.0]
    }
}
