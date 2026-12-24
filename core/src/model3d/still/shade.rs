//! The fragment shader of `core/shaders/model.wgsl` in Rust, for one sample of a still picture.
//!
//! The uniforms are the renderers' own (`FrameUniforms`, `MaterialUniforms`), so the light axes,
//! the texture transform, the alpha cutoff and the flags come from the same code. The lighting
//! numbers are repeated here: [`MIRRORED`] lists each with the text of `model.wgsl` it copies, and
//! `still::tests::the_lighting_numbers_are_the_shaders` fails when the shader changes one. Change
//! them in both places.
//!
//! Differences from the GPU: attributes are interpolated per sample from exact perspective-correct
//! barycentrics, the geometric normal is the triangle's, textures are bilinear on a reduced image
//! (no mipmaps), and `discard` of a masked material happens when the triangle is drawn
//! (`Shader::alpha`).

use super::super::shader::{FrameUniforms, MaterialUniforms};
use super::super::{AlphaMode, ModelFrame, Scene, TextureRef, Wrap};
use super::raster::clip_of;
use super::texels::{Texels, decode_srgb};
use super::{encode, view_proj_f64};

/// Each number of the lighting and the line of `model.wgsl` it comes from.
#[cfg(test)]
pub(super) const MIRRORED: &[&str] = &[
    "mix(0.07, 0.30, 0.5 + 0.5 * dot(direction, frame.up.xyz))",
    "clamp((dot(n, key) + 0.2) / 1.2, 0.0, 1.0)",
    "ambient + 0.66 * key_diffuse + 0.1 * fill_diffuse",
    "normalize(-0.8 * frame.right.xyz - 0.35 * frame.up.xyz + 0.5 * v)",
    "1.0 - 0.3 * metallic",
    "1.0 + 0.9 * (1.0 - sqrt(clamp(luminance, 0.0, 1.0)))",
    "vec3<f32>(0.2126, 0.7152, 0.0722)",
    "clamp(material.params.y, 0.06, 1.0)",
    "clamp(2.0 / (roughness * roughness * roughness * roughness) - 2.0, 4.0, 400.0)",
    "min((shininess + 8.0) / 25.0, 6.0)",
    "clamp(dot(n, key) * 4.0, 0.0, 1.0)",
    "1.6 * sky(reflected) * (1.0 - 0.5 * roughness)",
    "mix(vec3<f32>(0.04), albedo, metallic)",
    "diffuse_weight * lift * 0.92",
    "0.32 * highlight + metallic * surroundings",
    "if geometric_length > 1e-30",
    "if n_length > 1e-6",
];

pub(super) type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn normalize(a: V3) -> V3 {
    let l = length(a);
    if l > 0.0 { scale(a, 1.0 / l) } else { a }
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn xyz(v: [f32; 4]) -> V3 {
    [v[0], v[1], v[2]]
}

/// A material slot ready to shade with.
struct Slot {
    uniforms: MaterialUniforms,
    texture: Option<(usize, (Wrap, Wrap))>,
    cutoff: Option<f32>,
}

/// What interpolation gives at a sample.
struct Fragment {
    world: V3,
    normal: V3,
    uv: [f32; 2],
    /// Linear colour and alpha of the vertex colours.
    color: [f32; 4],
    /// Unit normal of the triangle (either side), or zero.
    face: V3,
}

/// The shaded sample: encoded colour and the alpha to blend with.
pub(super) struct Shaded {
    pub rgb: [u8; 3],
    pub alpha: f32,
}

pub(super) struct Shader<'a> {
    scene: &'a Scene,
    frame: FrameUniforms,
    view_proj: [f64; 16],
    slots: Vec<Slot>,
    textures: &'a [Option<Texels>],
    width: i32,
    height: i32,
}

impl<'a> Shader<'a> {
    pub(super) fn new(
        scene: &'a Scene,
        frame: &ModelFrame,
        textures: &'a [Option<Texels>],
        width: i32,
        height: i32,
    ) -> Self {
        let slot_of = |material: &super::super::Material| {
            let texture = material
                .base_color_texture
                .and_then(|TextureRef { texture, .. }| {
                    let t = scene.textures.get(texture as usize)?;
                    textures
                        .get(texture as usize)?
                        .as_ref()
                        .map(|_| (texture as usize, (t.wrap_s, t.wrap_t)))
                });
            let mut uniforms = MaterialUniforms::new(material);
            if material.glow_texture.is_some() {
                // The glow texture is not drawn here: its factor alone would light the whole surface.
                uniforms.emissive = [0.0; 4];
            }
            Slot {
                uniforms,
                texture,
                cutoff: match material.alpha {
                    AlphaMode::Mask(c) => Some(c),
                    _ => None,
                },
            }
        };
        // The default material takes the slot after the scene's own.
        let mut slots: Vec<Slot> = scene.materials.iter().map(slot_of).collect();
        slots.push(slot_of(&super::super::Material::default()));
        Self {
            scene,
            frame: FrameUniforms::new(frame, false),
            view_proj: view_proj_f64(frame),
            slots,
            textures,
            width,
            height,
        }
    }

    /// The eye in the world.
    pub(super) fn eye(&self) -> V3 {
        xyz(self.frame.eye)
    }

    pub(super) fn view_proj(&self) -> [f64; 16] {
        self.view_proj
    }

    /// The alpha cutoff of a masked slot.
    pub(super) fn cutoff(&self, slot: u32) -> Option<f32> {
        self.slots.get(slot as usize)?.cutoff
    }

    /// The alpha a masked material compares with its cutoff at a sample.
    pub(super) fn alpha(&self, slot: u32, first_index: usize, x: i32, y: i32) -> f32 {
        let (Some(s), Some(f)) = (
            self.slots.get(slot as usize),
            self.fragment(first_index, x, y),
        ) else {
            return 1.0;
        };
        self.albedo(s, &f)[3]
    }

    /// Base colour times vertex colour times texture, linear.
    fn albedo(&self, slot: &Slot, f: &Fragment) -> [f32; 4] {
        let texel = match slot.texture {
            Some((index, wrap)) => self.textures[index]
                .as_ref()
                .map_or([1.0; 4], |t| t.sample(self.transformed(slot, f.uv), wrap)),
            None => [1.0; 4],
        };
        let base = slot.uniforms.base_color;
        std::array::from_fn(|k| base[k] * f.color[k] * texel[k])
    }

    fn transformed(&self, slot: &Slot, uv: [f32; 2]) -> [f32; 2] {
        // The colour slot's transform.
        let (rx, ry) = (slot.uniforms.uv_x[0], slot.uniforms.uv_y[0]);
        [
            rx[0] * uv[0] + rx[1] * uv[1] + rx[2],
            ry[0] * uv[0] + ry[1] * uv[1] + ry[2],
        ]
    }

    /// The vertices of the triangle at `first_index`, interpolated at the centre of sample `(x, y)`.
    fn fragment(&self, first_index: usize, x: i32, y: i32) -> Option<Fragment> {
        let tri = self.scene.indices.get(first_index..first_index + 3)?;
        let v = [
            self.scene.vertices.get(tri[0] as usize)?,
            self.scene.vertices.get(tri[1] as usize)?,
            self.scene.vertices.get(tri[2] as usize)?,
        ];
        let clip = v.map(|v| clip_of(&self.view_proj, v.position));
        let ndc = [
            (f64::from(x) + 0.5) / f64::from(self.width) * 2.0 - 1.0,
            1.0 - (f64::from(y) + 0.5) / f64::from(self.height) * 2.0,
        ];
        let b = barycentrics(&clip, ndc)?.map(|c| c as f32);
        let mix3 = |get: &dyn Fn(usize) -> V3| -> V3 {
            add(
                add(scale(get(0), b[0]), scale(get(1), b[1])),
                scale(get(2), b[2]),
            )
        };
        let world = mix3(&|i| v[i].position);
        let normal = mix3(&|i| v[i].normal);
        let uv = [
            v[0].uv[0] * b[0] + v[1].uv[0] * b[1] + v[2].uv[0] * b[2],
            v[0].uv[1] * b[0] + v[1].uv[1] * b[1] + v[2].uv[1] * b[2],
        ];
        let color = std::array::from_fn(|k| {
            (0..3)
                .map(|i| {
                    let byte = v[i].color[k];
                    let c = if k < 3 {
                        decode_srgb(byte)
                    } else {
                        f32::from(byte) / 255.0
                    };
                    c * b[i]
                })
                .sum()
        });
        let face = cross(
            sub(v[1].position, v[0].position),
            sub(v[2].position, v[0].position),
        );
        let l = length(face);
        Some(Fragment {
            world,
            normal,
            uv,
            color,
            face: if l.is_finite() && l > 0.0 {
                scale(face, 1.0 / l)
            } else {
                [0.0; 3]
            },
        })
    }

    /// The light on a surface with unit normal `n` seen along `v`, as `lighting` in `model.wgsl`.
    pub(super) fn light(
        &self,
        albedo: V3,
        n: V3,
        v: V3,
        (metallic, roughness): (f32, f32),
        emissive: V3,
    ) -> V3 {
        let up = xyz(self.frame.up);
        let right = xyz(self.frame.right);
        let sky = |d: V3| mix(0.07, 0.30, 0.5 + 0.5 * dot(d, up));
        let key = normalize(xyz(self.frame.light));
        let fill = normalize(add(
            add(scale(right, -0.8), scale(up, -0.35)),
            scale(v, 0.5),
        ));

        let ambient = sky(n);
        let key_diffuse = ((dot(n, key) + 0.2) / 1.2).clamp(0.0, 1.0);
        let fill_diffuse = dot(n, fill).clamp(0.0, 1.0);
        let diffuse_light = ambient + 0.66 * key_diffuse + 0.1 * fill_diffuse;
        let diffuse_weight = 1.0 - 0.3 * metallic;
        let luminance = dot(albedo, [0.2126, 0.7152, 0.0722]);
        let lift = 1.0 + 0.9 * (1.0 - luminance.clamp(0.0, 1.0).sqrt());

        let f0: V3 = std::array::from_fn(|k| mix(0.04, albedo[k], metallic));
        let h = normalize(add(key, v));
        let r4 = roughness * roughness * roughness * roughness;
        let shininess = (2.0 / r4 - 2.0).clamp(4.0, 400.0);
        let normalization = ((shininess + 8.0) / 25.0).min(6.0);
        let highlight = dot(n, h).max(0.0).powf(shininess)
            * normalization
            * (dot(n, key) * 4.0).clamp(0.0, 1.0);
        let reflected = sub(scale(n, 2.0 * dot(v, n)), v);
        let surroundings = 1.6 * sky(reflected) * (1.0 - 0.5 * roughness);

        let diffuse = diffuse_light * diffuse_weight * lift * 0.92;
        let specular = 0.32 * highlight + metallic * surroundings;
        std::array::from_fn(|k| albedo[k] * diffuse + f0[k] * specular + emissive[k])
    }

    /// The colour of the sample, as `fs_main` computes it.
    pub(super) fn shade(&self, slot: u32, first_index: usize, x: i32, y: i32) -> Option<Shaded> {
        let slot = self.slots.get(slot as usize)?;
        let f = self.fragment(first_index, x, y)?;
        let u = &slot.uniforms;
        let albedo4 = self.albedo(slot, &f);
        let alpha = if u.flags[2] > 0.5 { albedo4[3] } else { 1.0 };
        let albedo = xyz(albedo4);
        let emissive = xyz(u.emissive);
        if u.flags[0] > 0.5 {
            return Some(pack(add(albedo, emissive), alpha));
        }

        let v = normalize(sub(xyz(self.frame.eye), f.world));
        // The side that faces the eye.
        let mut geometric = f.face;
        if length(geometric) > 1e-30 {
            if dot(geometric, v) < 0.0 {
                geometric = scale(geometric, -1.0);
            }
        } else {
            geometric = v;
        }
        let mut n = f.normal;
        let n_length = length(n);
        if n_length > 1e-6 {
            n = scale(n, 1.0 / n_length);
            if dot(n, geometric) < 0.0 {
                n = scale(n, -1.0);
            }
        } else {
            n = geometric;
        }

        let metallic = u.params[0].clamp(0.0, 1.0);
        let roughness = u.params[1].clamp(0.06, 1.0);
        let color = self.light(albedo, n, v, (metallic, roughness), emissive);
        Some(pack(color, alpha))
    }
}

fn pack(linear: V3, alpha: f32) -> Shaded {
    Shaded {
        rgb: linear.map(encode),
        alpha,
    }
}

/// Perspective-correct barycentrics of the point of the triangle that projects to `ndc`: the weights
/// `b` with `sum(b_i * clip_i)` on the line of sight, from the inverse of the matrix of the
/// corners' `x, y, w`. Valid for corners behind the camera too. `None` for a degenerate triangle.
fn barycentrics(clip: &[[f64; 4]; 3], ndc: [f64; 2]) -> Option<[f64; 3]> {
    let col = |i: usize| [clip[i][0], clip[i][1], clip[i][3]];
    let (c0, c1, c2) = (col(0), col(1), col(2));
    let p = [ndc[0], ndc[1], 1.0];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let l = [
        dot(p, cross(c1, c2)),
        dot(p, cross(c2, c0)),
        dot(p, cross(c0, c1)),
    ];
    let sum = l[0] + l[1] + l[2];
    if !sum.is_finite() || sum.abs() < 1e-300 {
        return None;
    }
    let b = l.map(|v| v / sum);
    b.iter().all(|v| v.is_finite()).then_some(b)
}
