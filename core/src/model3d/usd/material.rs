//! Materials: the UsdPreviewSurface a material's surface output leads to, with the images its
//! inputs read through UsdUVTexture nodes (and the UsdTransform2d and primvar readers on their
//! coordinates), found through connections, interface inputs of the material included.
//!
//! The scene's metal slot reads roughness in green and metalness in blue of one image, so only a
//! roughness and a metalness that come from one image's green and blue channels become a texture;
//! otherwise the constants stand and the images are counted as left out. An opacity that is not the
//! alpha of the colour image is left out the same way.

use std::collections::HashMap;
use std::path::PathBuf;

use super::assets::Place;
use super::layer::Value;
use super::stage::Stage;
use crate::model3d::scene::{
    AlphaMode, Material, Relief, Shadow, Texture, TextureRef, TextureRole, TextureTransform, Wrap,
};

const MAX_TEXTURES: usize = 1024;
/// Connections followed from one input.
const MAX_HOPS: usize = 8;

#[derive(Default)]
pub(super) struct Counts {
    pub separate_metal: usize,
    pub opacity_images: usize,
    pub unsupported_images: usize,
    pub other_channels: usize,
    pub too_many: usize,
}

#[derive(Default)]
pub(super) struct Materials {
    pub list: Vec<Material>,
    pub textures: Vec<Texture>,
    /// The primvar each material's first image reads its coordinates from.
    pub uv: Vec<String>,
    by_key: HashMap<(u32, bool), Option<u32>>,
    by_texture: HashMap<(Place, u8, u8, u8), u32>,
    pub counts: Counts,
    pub missing: Vec<PathBuf>,
}

/// What an input is: a constant, or the output of another node.
enum Input {
    Const(Value),
    Node {
        prim: u32,
        output: String,
        fallback: Option<Value>,
    },
}

/// An image read by a UsdUVTexture.
struct Image {
    place: Place,
    wrap_s: Wrap,
    wrap_t: Wrap,
    transform: Option<TextureTransform>,
    scale: [f32; 4],
    bias: [f32; 4],
    uv: String,
    /// The channel the connection asked for: `rgb`, `r`, `g`, `b` or `a`.
    channel: String,
}

fn f32s(v: &Value, n: usize) -> Option<Vec<f32>> {
    match v {
        Value::F(x) if x.len() == n => Some(x.iter().map(|&x| x as f32).collect()),
        _ => None,
    }
}

fn wrap(v: Option<Value>) -> Wrap {
    match v {
        Some(Value::S(s)) => match s.as_str() {
            "clamp" | "black" => Wrap::Clamp,
            "mirror" => Wrap::Mirror,
            _ => Wrap::Repeat,
        },
        _ => Wrap::Repeat,
    }
}

impl Materials {
    /// The scene material for a material prim, built the first time. `None` when the prim has no
    /// surface the reader understands.
    pub fn get(&mut self, stage: &mut Stage, prim: u32, double_sided: bool) -> Option<u32> {
        if let Some(&known) = self.by_key.get(&(prim, double_sided)) {
            return known;
        }
        let made = self.build(stage, prim, double_sided);
        self.by_key.insert((prim, double_sided), made);
        made
    }

    fn input(&self, stage: &mut Stage, prim: u32, name: &str, hops: usize) -> Option<Input> {
        let fallback = stage.attr(prim, name).map(|a| a.value);
        if hops < MAX_HOPS
            && let Some(target) = stage
                .path_list(prim, name, "connectionPaths")
                .first()
                .cloned()
            && let Some((path, prop)) = target.split_once('.')
            && let Some(t) = stage.prim_at(path)
        {
            if let Some(output) = prop.strip_prefix("outputs:") {
                return Some(Input::Node {
                    prim: t,
                    output: output.to_string(),
                    fallback,
                });
            }
            // An interface input of the material (or of a node group): follow it.
            if prop.starts_with("inputs:") {
                return self
                    .input(stage, t, prop, hops + 1)
                    .or(fallback.map(Input::Const));
            }
        }
        match fallback {
            Some(Value::Block) | None => None,
            Some(v) => Some(Input::Const(v)),
        }
    }

    fn shader_id(stage: &Stage, prim: u32) -> String {
        match stage.attr(prim, "info:id").map(|a| a.value) {
            Some(Value::S(s)) => s,
            _ => String::new(),
        }
    }

    fn surface(&self, stage: &mut Stage, material: u32) -> Option<u32> {
        for name in [
            "outputs:surface",
            "outputs:mtlx:surface",
            "outputs:glslfx:surface",
        ] {
            if let Some(Input::Node { prim, .. }) = self.input(stage, material, name, 0) {
                return Some(prim);
            }
        }
        // No usable output: any child shader that looks like a preview surface.
        stage.children(material).into_iter().find(|&c| {
            stage.type_name(c) == "Shader" && Self::shader_id(stage, c).contains("PreviewSurface")
        })
    }

    fn image(&mut self, stage: &mut Stage, node: u32, output: &str) -> Option<Image> {
        if Self::shader_id(stage, node) != "UsdUVTexture" {
            return None;
        }
        let file = stage.attr(node, "inputs:file").or_else(|| {
            // The file may come through an interface input.
            match self.input(stage, node, "inputs:file", 0) {
                Some(Input::Const(v)) => Some(super::stage::Attr {
                    value: v,
                    layer: 0,
                    node: 0,
                }),
                _ => None,
            }
        })?;
        let name = match &file.value {
            Value::S(s) => s.clone(),
            _ => return None,
        };
        let from = stage.place(file.layer).clone();
        let Some(place) = stage.assets.resolve(&from, &name) else {
            self.missing.push(PathBuf::from(&name));
            return None;
        };
        let lower = name.to_ascii_lowercase();
        if [
            ".exr", ".avif", ".hdr", ".tx", ".tif", ".tiff", ".heic", ".dds",
        ]
        .iter()
        .any(|e| lower.ends_with(e))
        {
            self.counts.unsupported_images += 1;
            return None;
        }
        let get = |s: &mut Stage, n: &str| s.attr(node, n).map(|a| a.value);
        let scale = get(stage, "inputs:scale")
            .and_then(|v| f32s(&v, 4))
            .unwrap_or(vec![1.0; 4]);
        let bias = get(stage, "inputs:bias")
            .and_then(|v| f32s(&v, 4))
            .unwrap_or(vec![0.0; 4]);
        let mut image = Image {
            place,
            wrap_s: wrap(get(stage, "inputs:wrapS")),
            wrap_t: wrap(get(stage, "inputs:wrapT")),
            transform: None,
            scale: [scale[0], scale[1], scale[2], scale[3]],
            bias: [bias[0], bias[1], bias[2], bias[3]],
            uv: "st".into(),
            channel: output.to_string(),
        };
        // Follow the coordinates: transforms, then the primvar reader.
        let mut at = self.input(stage, node, "inputs:st", 0);
        for _ in 0..MAX_HOPS {
            let Some(Input::Node { prim, .. }) = at else {
                break;
            };
            let id = Self::shader_id(stage, prim);
            if id == "UsdTransform2d" {
                let num = |s: &mut Stage, n: &str, d: &[f32]| {
                    get(s, n)
                        .and_then(|v| f32s(&v, d.len()))
                        .unwrap_or(d.to_vec())
                };
                let sc = num(stage, "inputs:scale", &[1.0, 1.0]);
                let tr = num(stage, "inputs:translation", &[0.0, 0.0]);
                if image.transform.is_none() {
                    // The image's v runs downwards in the scene.
                    image.transform = Some(TextureTransform {
                        offset: [tr[0], 1.0 - sc[1] - tr[1]],
                        rotation: 0.0,
                        scale: [sc[0], sc[1]],
                    });
                }
                at = self.input(stage, prim, "inputs:in", 0);
            } else {
                if id.starts_with("UsdPrimvarReader")
                    && let Some(Input::Const(Value::S(v))) =
                        self.input(stage, prim, "inputs:varname", 0)
                {
                    image.uv = v;
                }
                break;
            }
        }
        Some(image)
    }

    fn texture(
        &mut self,
        stage: &mut Stage,
        image: &Image,
        role: TextureRole,
    ) -> Option<TextureRef> {
        let kind = match role {
            TextureRole::Color => 0,
            TextureRole::Glow => 1,
            TextureRole::Data => 2,
            _ => 3,
        };
        let key = (
            image.place.clone(),
            kind,
            image.wrap_s as u8,
            image.wrap_t as u8,
        );
        let index = match self.by_texture.get(&key) {
            Some(&i) => i,
            None => {
                if self.textures.len() >= MAX_TEXTURES {
                    self.counts.too_many += 1;
                    return None;
                }
                let source = stage.assets.image(&image.place)?;
                self.textures.push(Texture {
                    source,
                    wrap_s: image.wrap_s,
                    wrap_t: image.wrap_t,
                    role,
                });
                let i = self.textures.len() as u32 - 1;
                self.by_texture.insert(key, i);
                i
            }
        };
        Some(TextureRef {
            texture: index,
            transform: image.transform,
        })
    }

    /// The image behind an input when it is the output of a texture node.
    fn textured(&mut self, stage: &mut Stage, input: &Option<Input>) -> Option<Image> {
        match input {
            Some(Input::Node { prim, output, .. }) => self.image(stage, *prim, output),
            _ => None,
        }
    }

    fn build(&mut self, stage: &mut Stage, material: u32, double_sided: bool) -> Option<u32> {
        let shader = self.surface(stage, material)?;
        let name = stage.prims[material as usize].name.clone();
        let mut m = Material {
            name,
            double_sided,
            ..Material::default()
        };
        let mut uv = String::new();
        macro_rules! input {
            ($n:expr) => {
                self.input(stage, shader, $n, 0)
            };
        }
        let constant = |i: &Option<Input>| -> Option<Value> {
            match i {
                Some(Input::Const(v)) => Some(v.clone()),
                Some(Input::Node { fallback, .. }) => fallback.clone(),
                None => None,
            }
        };

        // Colour.
        let diffuse = input!("inputs:diffuseColor");
        let color_image = self.textured(stage, &diffuse);
        let base = constant(&diffuse).and_then(|v| f32s(&v, 3));
        match &color_image {
            Some(img) if img.channel == "rgb" => {
                m.base_color_texture = self.texture(stage, img, TextureRole::Color);
                if m.base_color_texture.is_some() {
                    uv = img.uv.clone();
                    m.base_color = [img.scale[0], img.scale[1], img.scale[2], 1.0];
                }
            }
            _ => {
                let c = base.unwrap_or(vec![0.18; 3]);
                m.base_color = [c[0], c[1], c[2], 1.0];
            }
        }

        // Opacity.
        let opacity = input!("inputs:opacity");
        let threshold = constant(&input!("inputs:opacityThreshold"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        match (&opacity, self.textured(stage, &opacity)) {
            (_, Some(img)) => {
                let same = color_image.as_ref().is_some_and(|c| c.place == img.place);
                if same && img.channel == "a" {
                    m.alpha = if threshold > 0.0 {
                        AlphaMode::Mask(threshold)
                    } else {
                        AlphaMode::Blend
                    };
                } else {
                    self.counts.opacity_images += 1;
                }
            }
            (o, None) => {
                if let Some(a) = constant(o).and_then(|v| v.as_f64()).filter(|&a| a < 1.0) {
                    m.base_color[3] = a.clamp(0.0, 1.0) as f32;
                    m.alpha = if threshold > 0.0 {
                        AlphaMode::Mask(threshold)
                    } else {
                        AlphaMode::Blend
                    };
                }
            }
        }

        // Metalness and roughness.
        let (rough, metal) = (input!("inputs:roughness"), input!("inputs:metallic"));
        let (rough_image, metal_image) =
            (self.textured(stage, &rough), self.textured(stage, &metal));
        m.roughness = constant(&rough).and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
        m.metallic = constant(&metal).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        match (&rough_image, &metal_image) {
            (Some(r), Some(t)) if r.place == t.place && r.channel == "g" && t.channel == "b" => {
                m.metal_texture = self.texture(stage, r, TextureRole::Data);
                m.roughness = 1.0;
                m.metallic = 1.0;
            }
            (Some(r), None) if r.channel == "g" && m.metallic == 0.0 => {
                m.metal_texture = self.texture(stage, r, TextureRole::Data);
                m.roughness = 1.0;
            }
            (None, None) => {}
            _ => self.counts.separate_metal += 1,
        }

        // Normal map.
        let normal = input!("inputs:normal");
        if let Some(img) = self.textured(stage, &normal)
            && img.channel == "rgb"
            && let Some(texture) = self.texture(stage, &img, TextureRole::Normal)
        {
            // A normal is `scale * texel + bias`: the standard 2 and -1 is the plain decoding.
            let scale = if img.scale[0] == 1.0 && img.bias[0] == 0.0 {
                1.0
            } else {
                img.scale[0] / 2.0
            };
            m.relief = Some(Relief { texture, scale });
            if uv.is_empty() {
                uv = img.uv.clone();
            }
        }

        // Emission.
        let emissive = input!("inputs:emissiveColor");
        if let Some(img) = self.textured(stage, &emissive)
            && img.channel == "rgb"
            && let Some(texture) = self.texture(stage, &img, TextureRole::Glow)
        {
            m.glow_texture = Some(texture);
            m.emissive = [img.scale[0], img.scale[1], img.scale[2]];
        } else if let Some(c) = constant(&emissive).and_then(|v| f32s(&v, 3)) {
            m.emissive = [c[0], c[1], c[2]];
        }

        // Occlusion.
        let occlusion = input!("inputs:occlusion");
        if let Some(img) = self.textured(stage, &occlusion) {
            if img.channel == "r" {
                if let Some(texture) = self.texture(stage, &img, TextureRole::Data) {
                    m.shadow = Some(Shadow {
                        texture,
                        strength: 1.0,
                    });
                }
            } else {
                self.counts.other_channels += 1;
            }
        }

        if uv.is_empty() {
            uv = "st".into();
        }
        self.list.push(m);
        self.uv.push(uv);
        Some(self.list.len() as u32 - 1)
    }
}
