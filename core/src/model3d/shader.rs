//! The shader of the model renderers: the text translated from `core/shaders/model.wgsl` at build
//! time, and the two uniform blocks it reads, laid out as the shader declares them.
//!
//! Both renderers (OpenGL in core, Direct3D 11 in the Windows app) fill [`FrameUniforms`] and
//! [`MaterialUniforms`] with the same code, so the light, the colour rules and the texture
//! transform cannot drift apart. Every field is a `f32` in groups of four, so the Rust layout is the
//! `std140` layout and the HLSL `cbuffer` layout at once.

use super::math::{Mat4, multiply};
use super::{AlphaMode, Material, ModelFrame};

/// GLSL 1.50 (OpenGL 3.2 core), vertex stage.
pub const GLSL150_VERTEX: &str = include_str!(concat!(env!("OUT_DIR"), "/model.150.vert"));
/// GLSL 1.50 (OpenGL 3.2 core), fragment stage.
pub const GLSL150_FRAGMENT: &str = include_str!(concat!(env!("OUT_DIR"), "/model.150.frag"));
/// GLSL ES 3.00 (OpenGL ES 3.0), vertex stage.
pub const GLSL_ES300_VERTEX: &str = include_str!(concat!(env!("OUT_DIR"), "/model.es300.vert"));
/// GLSL ES 3.00 (OpenGL ES 3.0), fragment stage.
pub const GLSL_ES300_FRAGMENT: &str = include_str!(concat!(env!("OUT_DIR"), "/model.es300.frag"));

/// HLSL shader model 5.0 with both stages. Compile the entry points [`HLSL_VERTEX_ENTRY`] as `vs_5_0`
/// and [`HLSL_FRAGMENT_ENTRY`] as `ps_5_0`. Registers: `b0` [`FrameUniforms`], `b1`
/// [`MaterialUniforms`], `t0` the base colour texture (an sRGB format), `s0` its sampler. The vertex
/// inputs are the semantic `LOC` with index 0 (position), 1 (normal), 2 (uv) and 3 (colour,
/// `R8G8B8A8_UNORM`). The clip position is written as given: pass projection matrices with
/// [`DepthRange::ZeroToOne`](super::DepthRange). The shader does not cull, so the rasterizer state
/// must not either (`D3D11_CULL_NONE`). Matrices are uploaded as they are: [`Mat4`] is the memory
/// order the shader expects.
pub const HLSL: &str = include_str!(concat!(env!("OUT_DIR"), "/model.hlsl"));
pub const HLSL_VERTEX_ENTRY: &str = "vs_main";
pub const HLSL_FRAGMENT_ENTRY: &str = "fs_main";

/// What GLSL needs to bind by name (the text has no binding qualifiers).
pub mod glsl_layout {
    include!(concat!(env!("OUT_DIR"), "/model_shader_layout.rs"));
}

/// The per-frame block (`b0`, WGSL group 0): 144 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameUniforms {
    pub view_proj: Mat4,
    pub eye: [f32; 4],
    pub light: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    /// `x` is 1 while the edges of the triangles are drawn.
    pub params: [f32; 4],
}

impl FrameUniforms {
    pub const SIZE: usize = 144;

    /// The block for one picture. `flip_y` mirrors the image vertically (a target whose first row
    /// is the top).
    pub fn new(frame: &ModelFrame, flip_y: bool) -> Self {
        let mut view_proj = multiply(&frame.projection, &frame.view);
        if flip_y {
            for column in view_proj.as_chunks_mut::<4>().0 {
                column[1] = -column[1];
            }
        }
        let v = &frame.view;
        // The rows of the rotation part of the view matrix are the camera's axes in the world.
        Self {
            view_proj,
            eye: [frame.eye[0], frame.eye[1], frame.eye[2], 1.0],
            light: [frame.light[0], frame.light[1], frame.light[2], 0.0],
            right: [v[0], v[4], v[8], 0.0],
            up: [v[1], v[5], v[9], 0.0],
            params: [f32::from(u8::from(frame.wireframe)), 0.0, 0.0, 0.0],
        }
    }

    /// The same block drawing the edges.
    pub fn with_edges(mut self) -> Self {
        self.params[0] = 1.0;
        self
    }

    pub fn as_bytes(&self) -> &[u8] {
        block_as_bytes(self)
    }
}

/// The per-material block (`b1`, WGSL group 1): 96 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialUniforms {
    /// Linear, straight alpha.
    pub base_color: [f32; 4],
    pub emissive: [f32; 4],
    pub uv_x: [f32; 4],
    pub uv_y: [f32; 4],
    /// Metallic, roughness, alpha cutoff.
    pub params: [f32; 4],
    /// Unlit, masked, blended (each 0 or 1).
    pub flags: [f32; 4],
}

impl MaterialUniforms {
    pub const SIZE: usize = 96;

    pub fn new(material: &Material) -> Self {
        // `uv' = offset + rotate(rotation, uv * scale)` as two rows of a 2x3 matrix; the rotation is
        // the glTF extension's counter-clockwise matrix, `[cos -sin; sin cos]`.
        let (uv_x, uv_y) = match material.base_color_texture.and_then(|t| t.transform) {
            Some(t) => {
                let (sin, cos) = t.rotation.sin_cos();
                (
                    [cos * t.scale[0], -sin * t.scale[1], t.offset[0], 0.0],
                    [sin * t.scale[0], cos * t.scale[1], t.offset[1], 0.0],
                )
            }
            None => ([1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]),
        };
        let (cutoff, masked, blended) = match material.alpha {
            AlphaMode::Opaque => (0.0, 0.0, 0.0),
            AlphaMode::Mask(cutoff) => (cutoff, 1.0, 0.0),
            AlphaMode::Blend => (0.0, 0.0, 1.0),
        };
        let [r, g, b] = material.emissive;
        Self {
            base_color: material.base_color,
            emissive: [r, g, b, 0.0],
            uv_x,
            uv_y,
            params: [material.metallic, material.roughness, cutoff, 0.0],
            flags: [f32::from(u8::from(material.unlit)), masked, blended, 0.0],
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        block_as_bytes(self)
    }
}

/// The bytes of a uniform block.
fn block_as_bytes<T>(block: &T) -> &[u8] {
    // SAFETY: only called on the two `#[repr(C)]` structs above, made of `f32` arrays with no padding
    // (their sizes are asserted below), so every byte of the block is initialised.
    #[allow(unsafe_code)]
    unsafe {
        std::slice::from_raw_parts((block as *const T).cast::<u8>(), size_of::<T>())
    }
}

const _: () = assert!(size_of::<FrameUniforms>() == FrameUniforms::SIZE);
const _: () = assert!(size_of::<MaterialUniforms>() == MaterialUniforms::SIZE);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{TextureRef, TextureTransform, math::IDENTITY};

    fn frame() -> ModelFrame {
        ModelFrame {
            view: IDENTITY,
            projection: IDENTITY,
            eye: [1.0, 2.0, 3.0],
            light: [0.0, 1.0, 0.0],
            wireframe: false,
        }
    }

    #[test]
    fn the_blocks_have_the_size_the_shader_declares() {
        assert_eq!(FrameUniforms::new(&frame(), false).as_bytes().len(), 144);
        assert_eq!(
            MaterialUniforms::new(&Material::default()).as_bytes().len(),
            96
        );
    }

    #[test]
    fn the_camera_axes_come_from_the_view_rotation() {
        let u = FrameUniforms::new(&frame(), false);
        assert_eq!(u.right, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(u.up, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(u.eye, [1.0, 2.0, 3.0, 1.0]);
    }

    #[test]
    fn flipping_negates_the_clip_y_row() {
        let a = FrameUniforms::new(&frame(), false).view_proj;
        let b = FrameUniforms::new(&frame(), true).view_proj;
        for column in 0..4 {
            assert_eq!(b[column * 4 + 1], -a[column * 4 + 1]);
            assert_eq!(b[column * 4], a[column * 4]);
        }
    }

    #[test]
    fn the_texture_transform_is_two_matrix_rows() {
        let m = Material {
            base_color_texture: Some(TextureRef {
                texture: 0,
                transform: Some(TextureTransform {
                    offset: [0.25, 0.5],
                    rotation: std::f32::consts::FRAC_PI_2,
                    scale: [2.0, 3.0],
                }),
            }),
            ..Material::default()
        };
        let u = MaterialUniforms::new(&m);
        // uv = (1, 0): scaled to (2, 0), rotated by 90 degrees counter-clockwise to (0, 2), then moved.
        let apply = |uv: [f32; 2]| {
            [
                u.uv_x[0] * uv[0] + u.uv_x[1] * uv[1] + u.uv_x[2],
                u.uv_y[0] * uv[0] + u.uv_y[1] * uv[1] + u.uv_y[2],
            ]
        };
        let out = apply([1.0, 0.0]);
        assert!(
            (out[0] - 0.25).abs() < 1e-5 && (out[1] - 2.5).abs() < 1e-5,
            "{out:?}"
        );
    }

    #[test]
    fn alpha_modes_set_the_flags() {
        let mut m = Material {
            alpha: AlphaMode::Mask(0.4),
            ..Material::default()
        };
        let u = MaterialUniforms::new(&m);
        assert_eq!((u.flags[1], u.flags[2], u.params[2]), (1.0, 0.0, 0.4));
        m.alpha = AlphaMode::Blend;
        assert_eq!(MaterialUniforms::new(&m).flags[2], 1.0);
    }

    #[test]
    fn the_generated_text_has_both_stages_and_every_binding_name() {
        assert!(GLSL150_VERTEX.starts_with("#version 150"));
        assert!(GLSL_ES300_FRAGMENT.starts_with("#version 300 es"));
        assert!(HLSL.contains("vs_main") && HLSL.contains("fs_main"));
        assert!(GLSL150_VERTEX.contains(glsl_layout::GLSL150_ATTRIBUTES[0].0));
        assert!(GLSL150_FRAGMENT.contains(glsl_layout::GLSL150_SAMPLER));
        for (block, _) in glsl_layout::GLSL150_BLOCKS {
            assert!(GLSL150_VERTEX.contains(block) || GLSL150_FRAGMENT.contains(block));
        }
    }
}
