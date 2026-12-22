//! The data a loaded model is made of, ready to upload to a GPU as it is.

use std::path::PathBuf;
use std::sync::Arc;

use rayon::prelude::*;

use super::format::ModelFormat;

/// One interleaved vertex: 36 bytes, the layout of the GPU vertex buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Texture coordinates with the origin at the top left of the image (v grows downwards), as
    /// the decoded textures are stored; every loader converts to it.
    pub uv: [f32; 2],
    /// RGBA bytes that multiply the material's base colour (white when the file has no vertex
    /// colours). The colour is sRGB-encoded like the textures; alpha is linear.
    pub color: [u8; 4],
}

const _: () = assert!(std::mem::size_of::<Vertex>() == 36);

impl Default for Vertex {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            normal: [0.0; 3],
            uv: [0.0; 2],
            color: [255; 4],
        }
    }
}

/// A range of the index buffer drawn with one material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub first_index: u32,
    pub index_count: u32,
    /// Index into [`Scene::materials`]; `None` is the default material.
    pub material: Option<u32>,
}

/// How a material's alpha is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    /// Pixels below the cutoff are dropped.
    Mask(f32),
    Blend,
}

/// A material, with the values of glTF's metallic-roughness model. `base_color` and `emissive`
/// are linear (the textures and [`Vertex::color`] are sRGB, the renderer decodes them).
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub base_color_texture: Option<TextureRef>,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    pub unlit: bool,
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color: [1.0; 4],
            base_color_texture: None,
            alpha: AlphaMode::Opaque,
            double_sided: false,
            unlit: false,
            metallic: 0.0,
            roughness: 1.0,
            emissive: [0.0; 3],
        }
    }
}

/// A texture used by a material, with its optional UV transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureRef {
    /// Index into [`Scene::textures`].
    pub texture: u32,
    pub transform: Option<TextureTransform>,
}

/// `KHR_texture_transform`: `uv' = offset + rotate(rotation, uv * scale)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureTransform {
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: [f32; 2],
}

/// What a texture does outside the 0..1 range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    Repeat,
    Clamp,
    Mirror,
}

/// Where the encoded bytes of a texture are.
#[derive(Clone, Debug, PartialEq)]
pub enum TextureSource {
    File(PathBuf),
    Embedded {
        bytes: Arc<[u8]>,
        mime: Option<String>,
    },
}

/// A texture image that is not decoded yet; see [`decode_texture`](super::decode_texture).
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub source: TextureSource,
    pub wrap_s: Wrap,
    pub wrap_t: Wrap,
}

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: [0.0; 3],
            max: [0.0; 3],
        }
    }
}

const BOUNDS_CHUNK: usize = 1 << 16;

impl Bounds {
    /// The box around the vertices that have finite positions; a zero box when there are none.
    pub fn from_vertices(vertices: &[Vertex]) -> Self {
        let empty = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let merge = |a: ([f32; 3], [f32; 3]), b: ([f32; 3], [f32; 3])| {
            let mut out = a;
            for k in 0..3 {
                out.0[k] = out.0[k].min(b.0[k]);
                out.1[k] = out.1[k].max(b.1[k]);
            }
            out
        };
        let chunk = |vs: &[Vertex]| {
            let mut acc = empty;
            for v in vs {
                if v.position.iter().all(|c| c.is_finite()) {
                    for k in 0..3 {
                        acc.0[k] = acc.0[k].min(v.position[k]);
                        acc.1[k] = acc.1[k].max(v.position[k]);
                    }
                }
            }
            acc
        };
        let (min, max) = if vertices.len() > 4 * BOUNDS_CHUNK {
            vertices
                .par_chunks(BOUNDS_CHUNK)
                .map(chunk)
                .reduce(|| empty, merge)
        } else {
            chunk(vertices)
        };
        if min[0] > max[0] {
            Self::default()
        } else {
            Self { min, max }
        }
    }

    /// The middle of the box. Computed in `f64`, so a box that spans the whole `f32` range still
    /// has a finite centre.
    pub fn center(&self) -> [f32; 3] {
        std::array::from_fn(|k| (0.5 * (f64::from(self.min[k]) + f64::from(self.max[k]))) as f32)
    }

    /// Half the diagonal: the radius of the sphere around the box, in `f64`.
    pub(crate) fn radius_f64(&self) -> f64 {
        let d: [f64; 3] = std::array::from_fn(|k| f64::from(self.max[k]) - f64::from(self.min[k]));
        0.5 * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    /// Half the diagonal: the radius of the sphere around the box. A box wider than `f32` can
    /// hold gives `f32::MAX`.
    pub fn radius(&self) -> f32 {
        self.radius_f64().min(f64::from(f32::MAX)) as f32
    }
}

/// Which axis points up in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpAxis {
    Y,
    Z,
}

/// Something that did not stop the file from opening.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// A material library or texture the file names does not exist.
    MissingFile(PathBuf),
    /// A glTF extension that is ignored.
    IgnoredExtension(String),
    /// Parts of the file that were left out (for example degenerate faces).
    Skipped { what: String, count: usize },
}

/// A loaded model: one vertex buffer, one index buffer, and the materials and textures its parts use.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub format: ModelFormat,
    pub vertices: Vec<Vertex>,
    /// Triangle list; every part is a range of it.
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub bounds: Bounds,
    pub up: UpAxis,
    pub warnings: Vec<Warning>,
}

impl Scene {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }
}
