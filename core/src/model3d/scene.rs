//! The data a loaded model is made of, ready to upload to a GPU as it is.

use std::path::PathBuf;
use std::sync::Arc;

use rayon::prelude::*;

use super::format::ModelFormat;
use super::layers::{ModelLayer, ModelLayers};
use super::points::{CloudInfo, Point};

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
    /// The file's emissive factor. It scales the glow texture when there is one, so a renderer that
    /// does not read the texture must not draw it alone.
    pub emissive: [f32; 3],
    pub relief: Option<Relief>,
    /// Roughness in green and metallic in blue; `metallic` and `roughness` multiply them.
    pub metal_texture: Option<TextureRef>,
    pub glow_texture: Option<TextureRef>,
    pub shadow: Option<Shadow>,
}

/// A normal map and how strongly it bends the normal (glTF's `normalTexture.scale`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relief {
    pub texture: TextureRef,
    pub scale: f32,
}

/// A baked ambient occlusion texture (red channel) and how much it darkens (0 none, 1 all).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub texture: TextureRef,
    pub strength: f32,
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
            relief: None,
            metal_texture: None,
            glow_texture: None,
            shadow: None,
        }
    }
}

/// The roughness a Phong shininess exponent stands for (MTL `Ns`, FBX `Shininess`): 0 is fully
/// rough, 1000 gives 0.045.
pub(crate) fn roughness_from_shininess(shininess: f32) -> f32 {
    (2.0 / (shininess.max(0.0) + 2.0)).sqrt().clamp(0.0, 1.0)
}

/// A place of the material where a texture goes, in the order of the shader's bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Color,
    Relief,
    Metal,
    Glow,
    Shadow,
}

impl Slot {
    pub const ALL: [Slot; 5] = [
        Slot::Color,
        Slot::Relief,
        Slot::Metal,
        Slot::Glow,
        Slot::Shadow,
    ];

    /// The layer that switches this slot on.
    pub const fn layer(self) -> ModelLayer {
        match self {
            Slot::Color => ModelLayer::Color,
            Slot::Relief => ModelLayer::Relief,
            Slot::Metal => ModelLayer::Metal,
            Slot::Glow => ModelLayer::Glow,
            Slot::Shadow => ModelLayer::Shadows,
        }
    }
}

impl Material {
    /// The texture of a slot, with its transform.
    pub fn slot_texture(&self, slot: Slot) -> Option<TextureRef> {
        match slot {
            Slot::Color => self.base_color_texture,
            Slot::Relief => self.relief.map(|r| r.texture),
            Slot::Metal => self.metal_texture,
            Slot::Glow => self.glow_texture,
            Slot::Shadow => self.shadow.map(|s| s.texture),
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

/// `KHR_texture_transform`: `uv' = offset + rotate(rotation, uv * scale)`. The turn is
/// counter-clockwise as seen on the picture, whose v runs downwards: `[cos sin; -sin cos]`.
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
    /// Several images of one texture, best first: the first that can be decoded is used (a glTF
    /// texture in a format this build cannot read still has its plain PNG or JPEG).
    Choice(Arc<[TextureSource]>),
    /// One image made of channels of others (roughness in green and metal in blue of a glTF
    /// metal-roughness image, from the separate maps of a format that keeps them apart).
    Combined(Arc<Combine>),
}

/// Where a channel of a combined texture comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    /// The same value in every pixel.
    Value(u8),
    /// A channel (0 red .. 3 alpha) of an image, as `scale * value + bias` (values in 0..=1).
    Channel {
        source: TextureSource,
        channel: u8,
        scale: f32,
        bias: f32,
    },
}

impl Fill {
    /// A channel of an image as it is.
    pub fn channel(source: TextureSource, channel: u8) -> Self {
        Fill::Channel {
            source,
            channel,
            scale: 1.0,
            bias: 0.0,
        }
    }
}

/// What a combined texture is made of: its red, green, blue and alpha channels. The image has the
/// size of the biggest source; smaller ones are scaled up to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Combine {
    pub rgba: [Fill; 4],
}

impl Wrap {
    /// The index `i` of a row or column folded into `0..n` the way this mode says.
    pub(crate) fn index(self, i: i64, n: u32) -> usize {
        let n = i64::from(n.max(1));
        (match self {
            Wrap::Repeat => i.rem_euclid(n),
            Wrap::Clamp => i.clamp(0, n - 1),
            Wrap::Mirror => {
                let m = i.rem_euclid(2 * n);
                if m < n { m } else { 2 * n - 1 - m }
            }
        }) as usize
    }
}

/// What the pixels of a texture mean. It says how the GPU reads them (sRGB or not) and what the
/// decoder makes of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextureRole {
    /// Colour, sRGB.
    Color,
    /// Emissive colour, sRGB.
    Glow,
    /// Numbers in the channels, not colours: roughness and metal, occlusion.
    Data,
    /// A normal map, +Y up (glTF's orientation).
    Normal,
    /// A bump map of an OBJ material (`map_bump`): a grey height map becomes a normal map when it
    /// is decoded (`strength` is the `-bm` multiplier); a coloured image is a normal map already.
    Bump { strength: f32 },
}

impl TextureRole {
    /// True when the GPU decodes the texture from sRGB.
    pub const fn is_srgb(self) -> bool {
        matches!(self, TextureRole::Color | TextureRole::Glow)
    }

    /// The layers a texture of this role can serve (the material slots that use it decide which of
    /// them really need it: see [`Scene::texture_needs`]).
    pub const fn layers(self) -> ModelLayers {
        match self {
            TextureRole::Color => ModelLayers::only(ModelLayer::Color),
            TextureRole::Glow => ModelLayers::only(ModelLayer::Glow),
            TextureRole::Data => ModelLayers::only(ModelLayer::Metal).with(ModelLayer::Shadows),
            TextureRole::Normal | TextureRole::Bump { .. } => ModelLayers::only(ModelLayer::Relief),
        }
    }
}

/// A texture image that is not decoded yet; see [`decode_texture`](super::decode_texture). The
/// same image with another role is another `Texture`.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub source: TextureSource,
    pub wrap_s: Wrap,
    pub wrap_t: Wrap,
    pub role: TextureRole,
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
    /// A Blender file that Blender was asked to make the model of and could not: it shows as the
    /// starting mesh the file holds, without its modifiers.
    BlenderFailed,
    /// A Blender file opened where Blender cannot be started (inside the Flatpak sandbox): it shows
    /// as the starting mesh.
    BlenderUnreachable,
    /// A Blender file that names network addresses: Blender is not given it (opening it could reach the
    /// servers it names), so it shows as the starting mesh the file holds.
    BlendNetworkPaths,
    /// Objects of a Blender file shown without what Blender computes for them: modifiers (`names`,
    /// at most five) and kinds of object such as curves and text.
    MissingModifiers { objects: u32, names: Vec<String> },
}

/// A loaded model: one vertex buffer, one index buffer (maybe empty: a scan is only points), and the materials and textures its parts use.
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
    /// The file has colours per vertex (set by the loaders, which know it without a scan).
    pub vertex_colors: bool,
    /// Points drawn as small quads: a scan, or the points of a glTF. They may come with triangles.
    pub points: Vec<Point>,
    pub cloud: CloudInfo,
}

/// When a texture has to be decoded: the layers whose slots use it, and whether its alpha is needed
/// even with those off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureNeed {
    pub layers: ModelLayers,
    /// The alpha channel of a colour texture of a masked or blended material: the shape of the
    /// part (foliage) must not depend on the Color layer.
    pub alpha: bool,
}

impl TextureNeed {
    /// True when the texture has to be there with `active` layers on.
    pub fn is_needed(&self, active: ModelLayers) -> bool {
        self.alpha || self.layers.intersects(active)
    }

    /// How early the texture is wanted with `active` layers on: 0 colour, 1 relief, 2 metal and
    /// shadows, 3 glow. A texture several layers use comes with the earliest one that is on.
    pub fn rank(&self, active: ModelLayers) -> u8 {
        if self.alpha && !self.layers.intersects(active) {
            return 0;
        }
        self.layers
            .intersection(active)
            .iter()
            .map(|l| match l {
                ModelLayer::Color => 0,
                ModelLayer::Relief => 1,
                ModelLayer::Metal | ModelLayer::Shadows => 2,
                ModelLayer::Glow => 3,
            })
            .min()
            .unwrap_or(0)
    }
}

impl Scene {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// The layers the file really has, from its materials only (cheap). A layer that is absent
    /// changes nothing when switched, so the viewer does not offer it.
    pub fn layers(&self) -> ModelLayers {
        let mut out = if self.vertex_colors || self.cloud.colors {
            ModelLayers::only(ModelLayer::Color)
        } else {
            ModelLayers::NONE
        };
        for m in &self.materials {
            let rgb_white = m.base_color[..3].iter().all(|&c| c == 1.0);
            if m.base_color_texture.is_some() || !rgb_white || m.unlit {
                out = out.with(ModelLayer::Color);
            }
            // What the material adds to its colour, lit or not.
            if m.emissive.iter().any(|&c| c > 0.0) {
                out = out.with(ModelLayer::Glow);
            }
            if m.unlit {
                // An unlit material shows its colour (and its glow) whatever the other layers are.
                continue;
            }
            if m.relief.is_some_and(|r| r.scale != 0.0) {
                out = out.with(ModelLayer::Relief);
            }
            if m.metal_texture.is_some() || m.metallic > 0.0 || m.roughness < 1.0 {
                out = out.with(ModelLayer::Metal);
            }
            if m.shadow.is_some_and(|s| s.strength > 0.0) {
                out = out.with(ModelLayer::Shadows);
            }
        }
        out
    }

    /// For each texture, which layers need it: the slots of the materials that name it and that
    /// show something (no glow slot without an emissive colour, no shadow slot of strength 0, no
    /// relief slot of scale 0; an unlit material only has its colour and its glow). A texture no
    /// material names has an empty need.
    pub fn texture_needs(&self) -> Vec<TextureNeed> {
        let mut needs = vec![
            TextureNeed {
                layers: ModelLayers::NONE,
                alpha: false,
            };
            self.textures.len()
        ];
        for m in &self.materials {
            for slot in Slot::ALL {
                let shows = match slot {
                    Slot::Color => true,
                    Slot::Glow => m.emissive.iter().any(|&c| c > 0.0),
                    _ if m.unlit => false,
                    Slot::Relief => m.relief.is_some_and(|r| r.scale != 0.0),
                    Slot::Shadow => m.shadow.is_some_and(|s| s.strength > 0.0),
                    Slot::Metal => true,
                };
                if !shows {
                    continue;
                }
                let Some(need) = m
                    .slot_texture(slot)
                    .and_then(|t| needs.get_mut(t.texture as usize))
                else {
                    continue;
                };
                need.layers = need.layers.with(slot.layer());
                need.alpha |= slot == Slot::Color && m.alpha != AlphaMode::Opaque;
            }
        }
        needs
    }
}
