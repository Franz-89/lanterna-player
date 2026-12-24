//! The shader of the model renderers: the text translated from `core/shaders/model.wgsl` at build
//! time, and the two uniform blocks it reads, laid out as the shader declares them.
//!
//! Both renderers (OpenGL in core, Direct3D 11 in the Windows app) fill [`FrameUniforms`] and
//! [`MaterialUniforms`] with the same code, so the light, the colour rules and the texture
//! transform cannot drift apart. Every field is a `f32` in groups of four, so the Rust layout is the
//! `std140` layout and the HLSL `cbuffer` layout at once.

use super::math::{Mat4, multiply};
use super::{AlphaMode, CloudInfo, Material, ModelFrame, ModelLayer, Slot, points_drawn};

/// GLSL 1.50 (OpenGL 3.2 core), vertex stage.
pub const GLSL150_VERTEX: &str = include_str!(concat!(env!("OUT_DIR"), "/model.150.vert"));
/// GLSL 1.50 (OpenGL 3.2 core), fragment stage.
pub const GLSL150_FRAGMENT: &str = include_str!(concat!(env!("OUT_DIR"), "/model.150.frag"));
/// GLSL ES 3.00 (OpenGL ES 3.0), vertex stage.
pub const GLSL_ES300_VERTEX: &str = include_str!(concat!(env!("OUT_DIR"), "/model.es300.vert"));
/// GLSL ES 3.00 (OpenGL ES 3.0), fragment stage.
pub const GLSL_ES300_FRAGMENT: &str = include_str!(concat!(env!("OUT_DIR"), "/model.es300.frag"));

/// The same for the points of a cloud (`point_vs`, `point_fs`): GLSL 1.50 and ES 3.00.
pub const POINTS_GLSL150_VERTEX: &str = include_str!(concat!(env!("OUT_DIR"), "/points.150.vert"));
pub const POINTS_GLSL150_FRAGMENT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/points.150.frag"));
pub const POINTS_GLSL_ES300_VERTEX: &str =
    include_str!(concat!(env!("OUT_DIR"), "/points.es300.vert"));
pub const POINTS_GLSL_ES300_FRAGMENT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/points.es300.frag"));

/// HLSL shader model 5.0 with both stages. Compile the entry points [`HLSL_VERTEX_ENTRY`] as `vs_5_0`
/// and [`HLSL_FRAGMENT_ENTRY`] as `ps_5_0`. Registers: `b0` [`FrameUniforms`], `b1`
/// [`MaterialUniforms`], `t0` to `t4` the textures of the five [`Slot`]s (colour and glow are sRGB formats,
/// the others are not: see [`slots`](super::slots)), `s0` to `s4` their samplers (one per texture: the wrap modes
/// differ). The vertex
/// inputs are the semantic `LOC` with index 0 (position), 1 (normal), 2 (uv) and 3 (colour,
/// `R8G8B8A8_UNORM`). The clip position is written as given: pass projection matrices with
/// [`DepthRange::ZeroToOne`](super::DepthRange). The shader does not cull, so the rasterizer state
/// must not either (`D3D11_CULL_NONE`). Matrices are uploaded as they are: [`Mat4`] is the memory
/// order the shader expects.
pub const HLSL: &str = include_str!(concat!(env!("OUT_DIR"), "/model.hlsl"));
pub const HLSL_VERTEX_ENTRY: &str = "vs_main";
pub const HLSL_FRAGMENT_ENTRY: &str = "fs_main";
/// The entry points of a cloud in the same text: draw 4 vertices (a strip) per instance, one
/// instance per [`Point`](super::Point) (`LOC0` position, `LOC1` colour `R8G8B8A8_UNORM`, `LOC2` normal
/// `R8G8B8A8_SNORM`); `b0` is the [`FrameUniforms`], `b2` the [`CloudUniforms`].
pub const HLSL_POINT_VERTEX_ENTRY: &str = "point_vs";
pub const HLSL_POINT_FRAGMENT_ENTRY: &str = "point_fs";

/// What GLSL needs to bind by name (the text has no binding qualifiers).
pub mod glsl_layout {
    include!(concat!(env!("OUT_DIR"), "/model_shader_layout.rs"));
}

/// The per-frame block (`b0`, WGSL group 0): 160 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameUniforms {
    pub view_proj: Mat4,
    pub eye: [f32; 4],
    pub light: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    /// `x` is 1 while the edges of the triangles are drawn, `y` is 1 when the Shadows layer is on.
    pub params: [f32; 4],
    /// 1 when the layer is on: colour, relief, metal, glow.
    pub layers: [f32; 4],
}

impl FrameUniforms {
    pub const SIZE: usize = 160;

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
        let on = |layer| f32::from(u8::from(frame.layers.contains(layer)));
        // The rows of the rotation part of the view matrix are the camera's axes in the world.
        Self {
            view_proj,
            eye: [frame.eye[0], frame.eye[1], frame.eye[2], 1.0],
            light: [frame.light[0], frame.light[1], frame.light[2], 0.0],
            right: [v[0], v[4], v[8], 0.0],
            up: [v[1], v[5], v[9], 0.0],
            params: [
                f32::from(u8::from(frame.wireframe)),
                on(ModelLayer::Shadows),
                0.0,
                0.0,
            ],
            layers: [
                on(ModelLayer::Color),
                on(ModelLayer::Relief),
                on(ModelLayer::Metal),
                on(ModelLayer::Glow),
            ],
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

/// A point never takes less than this many pixels, so a far cloud does not vanish.
pub const POINT_MIN_PIXELS: f32 = 1.5;
/// A point never takes more than this many pixels, so a close one does not swallow the screen.
pub const POINT_MAX_PIXELS: f32 = 16.0;

/// The block of a cloud (`b2`, WGSL group 2): 48 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudUniforms {
    /// The diameter in world units, the least and the most in pixels, pixels per world unit at
    /// distance 1.
    pub size: [f32; 4],
    /// 1 / width and 1 / height of the viewport, in pixels.
    pub pixel: [f32; 4],
    /// The soft ramp along the up axis (see [`CloudInfo::ramp`]).
    pub ramp: [f32; 4],
}

impl CloudUniforms {
    pub const SIZE: usize = 48;

    /// The block for drawing the cloud of a scene with `total` points in a viewport of `width` x
    /// `height` pixels, and how many points to draw (see [`points_drawn`](super::points_drawn)): a
    /// partial draw makes each point larger so the surface stays closed.
    pub fn new(
        frame: &ModelFrame,
        cloud: &CloudInfo,
        total: usize,
        (width, height): (u32, u32),
    ) -> (Self, usize) {
        let (count, grow) = points_drawn(total, frame.point_budget);
        let (w, h) = (width.max(1) as f32, height.max(1) as f32);
        let uniforms = Self {
            size: [
                cloud.size * grow,
                POINT_MIN_PIXELS,
                POINT_MAX_PIXELS,
                // The projection's scale of y, times half the height: pixels at distance 1.
                frame.projection[5].abs() * 0.5 * h,
            ],
            pixel: [1.0 / w, 1.0 / h, 0.0, 0.0],
            ramp: cloud.ramp,
        };
        (uniforms, count)
    }

    pub fn as_bytes(&self) -> &[u8] {
        block_as_bytes(self)
    }
}

/// The per-material block (`b1`, WGSL group 1): 224 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialUniforms {
    /// Linear, straight alpha.
    pub base_color: [f32; 4],
    /// The emissive factor and, in `w`, the scale of the relief.
    pub emissive: [f32; 4],
    /// The first rows of the texture transforms of the five slots (see [`Slot`]).
    pub uv_x: [[f32; 4]; 5],
    /// The second rows.
    pub uv_y: [[f32; 4]; 5],
    /// Metallic, roughness, alpha cutoff, how much the shadow texture darkens.
    pub params: [f32; 4],
    /// Unlit, masked, blended, has a relief texture (each 0 or 1).
    pub flags: [f32; 4],
}

impl MaterialUniforms {
    pub const SIZE: usize = 224;

    pub fn new(material: &Material) -> Self {
        // `uv' = offset + rotate(rotation, uv * scale)` as two rows of a 2x3 matrix; the turn is
        // counter-clockwise on the picture, whose v runs downwards: `[cos sin; -sin cos]`.
        let mut uv_x = [[1.0, 0.0, 0.0, 0.0]; 5];
        let mut uv_y = [[0.0, 1.0, 0.0, 0.0]; 5];
        for (k, slot) in Slot::ALL.into_iter().enumerate() {
            if let Some(t) = material.slot_texture(slot).and_then(|t| t.transform) {
                let (sin, cos) = t.rotation.sin_cos();
                uv_x[k] = [cos * t.scale[0], sin * t.scale[1], t.offset[0], 0.0];
                uv_y[k] = [-sin * t.scale[0], cos * t.scale[1], t.offset[1], 0.0];
            }
        }
        let (cutoff, masked, blended) = match material.alpha {
            AlphaMode::Opaque => (0.0, 0.0, 0.0),
            AlphaMode::Mask(cutoff) => (cutoff, 1.0, 0.0),
            AlphaMode::Blend => (0.0, 0.0, 1.0),
        };
        let [r, g, b] = material.emissive;
        Self {
            base_color: material.base_color,
            emissive: [r, g, b, material.relief.map_or(1.0, |r| r.scale)],
            uv_x,
            uv_y,
            params: [
                material.metallic,
                material.roughness,
                cutoff,
                material.shadow.map_or(0.0, |s| s.strength),
            ],
            flags: [
                f32::from(u8::from(material.unlit)),
                masked,
                blended,
                f32::from(u8::from(material.relief.is_some())),
            ],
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
const _: () = assert!(size_of::<CloudUniforms>() == CloudUniforms::SIZE);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{
        ModelLayer, ModelLayers, Relief, Shadow, TextureRef, TextureTransform, math::IDENTITY,
    };
    use std::mem::offset_of;

    fn frame_with(layers: ModelLayers) -> ModelFrame {
        ModelFrame {
            view: IDENTITY,
            projection: IDENTITY,
            eye: [1.0, 2.0, 3.0],
            light: [0.0, 1.0, 0.0],
            wireframe: false,
            layers,
            point_budget: usize::MAX,
        }
    }

    fn frame() -> ModelFrame {
        frame_with(ModelLayers::ALL)
    }

    #[test]
    fn the_blocks_are_laid_out_as_the_shader_declares_them() {
        assert_eq!(FrameUniforms::new(&frame(), false).as_bytes().len(), 160);
        assert_eq!(
            MaterialUniforms::new(&Material::default()).as_bytes().len(),
            224
        );
        // The offsets of `Frame` and `Material` in `model.wgsl`, in bytes.
        assert_eq!(offset_of!(FrameUniforms, params), 128);
        assert_eq!(offset_of!(FrameUniforms, layers), 144);
        assert_eq!(offset_of!(MaterialUniforms, emissive), 16);
        assert_eq!(offset_of!(MaterialUniforms, uv_x), 32);
        assert_eq!(offset_of!(MaterialUniforms, uv_y), 112);
        assert_eq!(offset_of!(MaterialUniforms, params), 192);
        assert_eq!(offset_of!(MaterialUniforms, flags), 208);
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
    fn the_layers_of_the_frame_become_switches() {
        let u = FrameUniforms::new(&frame(), false);
        assert_eq!(u.layers, [1.0; 4]);
        assert_eq!(u.params[1], 1.0, "shadows");
        let off = ModelLayers::ALL
            .without(ModelLayer::Relief)
            .without(ModelLayer::Shadows);
        let u = FrameUniforms::new(&frame_with(off), false);
        assert_eq!(u.layers, [1.0, 0.0, 1.0, 1.0]);
        assert_eq!(u.params[1], 0.0);
        let none = FrameUniforms::new(&frame_with(ModelLayers::NONE), false);
        assert_eq!((none.layers, none.params[1]), ([0.0; 4], 0.0));
    }

    #[test]
    fn each_slot_has_its_own_texture_transform() {
        let moved = |x: f32| TextureRef {
            texture: 0,
            transform: Some(TextureTransform {
                offset: [x, 0.0],
                rotation: 0.0,
                scale: [1.0, 1.0],
            }),
        };
        let m = Material {
            relief: Some(Relief {
                texture: moved(0.5),
                scale: 2.0,
            }),
            glow_texture: Some(moved(0.25)),
            ..Material::default()
        };
        let u = MaterialUniforms::new(&m);
        let offsets: Vec<f32> = (0..5).map(|k| u.uv_x[k][2]).collect();
        assert_eq!(offsets, [0.0, 0.5, 0.0, 0.25, 0.0]);
        assert_eq!(u.uv_x[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(u.uv_y[0], [0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn relief_and_shadow_ride_in_the_spare_components() {
        let plain = MaterialUniforms::new(&Material::default());
        assert_eq!((plain.flags[3], plain.params[3]), (0.0, 0.0));
        let m = Material {
            relief: Some(Relief {
                texture: TextureRef {
                    texture: 0,
                    transform: None,
                },
                scale: 0.75,
            }),
            shadow: Some(Shadow {
                texture: TextureRef {
                    texture: 1,
                    transform: None,
                },
                strength: 0.5,
            }),
            emissive: [0.1, 0.2, 0.3],
            ..Material::default()
        };
        let u = MaterialUniforms::new(&m);
        assert_eq!(u.flags[3], 1.0);
        assert_eq!(u.emissive, [0.1, 0.2, 0.3, 0.75]);
        assert_eq!(u.params[3], 0.5);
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
        // uv = (1, 0): scaled to (2, 0), turned by 90 degrees counter-clockwise on the
        // picture (v runs downwards) to (0, -2), then moved.
        let apply = |uv: [f32; 2]| {
            let (x, y) = (u.uv_x[0], u.uv_y[0]);
            [
                x[0] * uv[0] + x[1] * uv[1] + x[2],
                y[0] * uv[0] + y[1] * uv[1] + y[2],
            ]
        };
        let out = apply([1.0, 0.0]);
        assert!(
            (out[0] - 0.25).abs() < 1e-5 && (out[1] + 1.5).abs() < 1e-5,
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
        assert_eq!(glsl_layout::GLSL150_SAMPLERS.len(), 5);
        assert_eq!(glsl_layout::GLSL_ES300_SAMPLERS.len(), 5);
        for sampler in glsl_layout::GLSL150_SAMPLERS {
            assert!(GLSL150_FRAGMENT.contains(sampler));
        }
        for (block, _) in glsl_layout::GLSL150_BLOCKS {
            assert!(GLSL150_VERTEX.contains(block) || GLSL150_FRAGMENT.contains(block));
        }
    }

    #[test]
    fn the_hlsl_has_five_textures_and_five_samplers_in_slot_order() {
        for k in 0..5 {
            assert!(
                HLSL.contains(&format!(": register(t{k})")),
                "texture register t{k}"
            );
            assert!(
                HLSL.contains(&format!(": register(s{k})")),
                "sampler register s{k}"
            );
        }
        // Slot order: colour, relief, metal, glow, shadow.
        let register_of = |name: &str| {
            HLSL.lines()
                .find(|l| l.contains(name) && l.contains("register(t"))
                .and_then(|l| l.split("register(t").nth(1))
                .map(|s| s.chars().next().unwrap())
        };
        for (k, name) in ["color", "relief", "metal", "glow", "shadow"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                register_of(&format!("{name}_texture")),
                char::from_digit(k as u32, 10),
                "{name}"
            );
        }
    }
}
