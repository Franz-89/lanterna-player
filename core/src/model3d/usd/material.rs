//! Materials: the UsdPreviewSurface a material's surface output leads to, with the images its
//! inputs read through UsdUVTexture nodes (and the UsdTransform2d and primvar readers on their
//! coordinates), found through connections, interface inputs of the material included.
//!
//! The scene's metal slot reads roughness in green and metalness in blue of one image, and the
//! alpha of the colour image is the opacity: where a file keeps them in other images or channels,
//! the texture is a combination (`TextureSource::Combined`) made when the textures are decoded.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::assets::Place;
use super::layer::Value;
use super::stage::Stage;
use crate::model3d::scene::{
    AlphaMode, Combine, Fill, Material, Relief, Shadow, Texture, TextureRef, TextureRole,
    TextureSource, TextureTransform, Wrap,
};

const MAX_TEXTURES: usize = 1024;
/// Connections followed from one input.
const MAX_HOPS: usize = 8;

#[derive(Default)]
pub(super) struct Counts {
    pub unsupported_images: usize,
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
    by_combined: HashMap<(String, u8, u8, u8), u32>,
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

fn role_kind(role: TextureRole) -> u8 {
    match role {
        TextureRole::Color => 0,
        TextureRole::Glow => 1,
        TextureRole::Data => 2,
        _ => 3,
    }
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
        // The file may come through interface inputs; its path means what the layer that wrote the
        // value means.
        let file = {
            let (mut at, mut name) = (node, "inputs:file".to_string());
            let mut found = None;
            for _ in 0..MAX_HOPS {
                let link = stage
                    .path_list(at, &name, "connectionPaths")
                    .first()
                    .cloned();
                match link.as_deref().and_then(|l| l.split_once('.')) {
                    Some((path, prop)) if prop.starts_with("inputs:") => {
                        match stage.prim_at(path) {
                            Some(t) => (at, name) = (t, prop.to_string()),
                            None => break,
                        }
                    }
                    _ => {
                        found = stage.attr(at, &name);
                        break;
                    }
                }
            }
            found.or_else(|| stage.attr(node, "inputs:file"))?
        };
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
                    s.attr(prim, n)
                        .and_then(|a| f32s(&a.value, d.len()))
                        .unwrap_or(d.to_vec())
                };
                let sc = num(stage, "inputs:scale", &[1.0, 1.0]);
                let tr = num(stage, "inputs:translation", &[0.0, 0.0]);
                let degrees = num(stage, "inputs:rotation", &[0.0])[0];
                if image.transform.is_none() {
                    // USD turns counter-clockwise with v up; the scene's v runs downwards, which
                    // flips the sense of the turn and moves the offset with it.
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    image.transform = Some(TextureTransform {
                        offset: [tr[0] - sc[1] * sin, 1.0 - tr[1] - sc[1] * cos],
                        rotation: degrees.to_radians(),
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
        let kind = role_kind(role);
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

    /// A channel of an image as a part of a combined texture.
    fn fill(&self, stage: &mut Stage, image: &Image) -> Option<Fill> {
        let channel = match image.channel.as_str() {
            "g" => 1,
            "b" => 2,
            "a" => 3,
            _ => 0,
        };
        Some(Fill::Channel {
            source: stage.assets.image(&image.place)?,
            channel,
            scale: image.scale[usize::from(channel)],
            bias: image.bias[usize::from(channel)],
        })
    }

    /// A texture of channels from several places, one texture for the same combination. The
    /// wrap modes and the coordinate transform are those of `like`.
    fn combined(&mut self, rgba: [Fill; 4], like: &Image, role: TextureRole) -> Option<TextureRef> {
        let key = format!(
            "{:?}",
            rgba.iter()
                .map(|f| match f {
                    Fill::Value(v) => format!("v{v}"),
                    Fill::Channel {
                        source,
                        channel,
                        scale,
                        bias,
                    } => format!(
                        "{}:{channel}:{}:{}",
                        self.source_key(source),
                        scale.to_bits(),
                        bias.to_bits()
                    ),
                })
                .collect::<Vec<_>>()
        );
        let key = (key, role_kind(role), like.wrap_s as u8, like.wrap_t as u8);
        let index = match self.by_combined.get(&key) {
            Some(&i) => i,
            None => {
                if self.textures.len() >= MAX_TEXTURES {
                    self.counts.too_many += 1;
                    return None;
                }
                self.textures.push(Texture {
                    source: TextureSource::Combined(Arc::new(Combine { rgba })),
                    wrap_s: like.wrap_s,
                    wrap_t: like.wrap_t,
                    role,
                });
                let i = self.textures.len() as u32 - 1;
                self.by_combined.insert(key, i);
                i
            }
        };
        Some(TextureRef {
            texture: index,
            transform: like.transform,
        })
    }

    /// A short text that tells two image sources apart without their bytes.
    fn source_key(&self, source: &TextureSource) -> String {
        match source {
            TextureSource::Embedded { bytes, .. } => {
                format!("e{:p}:{}", bytes.as_ptr(), bytes.len())
            }
            other => format!("{other:?}"),
        }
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
        let mode = if threshold > 0.0 {
            AlphaMode::Mask(threshold)
        } else {
            AlphaMode::Blend
        };
        match (&opacity, self.textured(stage, &opacity)) {
            (_, Some(img)) => {
                let same = color_image.as_ref().is_some_and(|c| c.place == img.place);
                if same && img.channel == "a" && m.base_color_texture.is_some() {
                    m.alpha = mode;
                } else if let Some(alpha) = self.fill(stage, &img) {
                    // The colour image's channels with the opacity's channel as alpha.
                    let rgb = match color_image.as_ref().filter(|c| c.channel == "rgb") {
                        Some(c) if m.base_color_texture.is_some() => {
                            let source = stage.assets.image(&c.place);
                            [0, 1, 2].map(|k| match &source {
                                Some(s) => Fill::channel(s.clone(), k),
                                None => Fill::Value(255),
                            })
                        }
                        _ => [Fill::Value(255), Fill::Value(255), Fill::Value(255)],
                    };
                    let [r, g, b] = rgb;
                    let wraps = color_image.as_ref().unwrap_or(&img);
                    if let Some(t) = self.combined([r, g, b, alpha], wraps, TextureRole::Color) {
                        m.base_color_texture = Some(t);
                        m.alpha = mode;
                        if uv.is_empty() {
                            uv = img.uv.clone();
                        }
                    }
                }
            }
            (o, None) => {
                if let Some(a) = constant(o).and_then(|v| v.as_f64()).filter(|&a| a < 1.0) {
                    m.base_color[3] = a.clamp(0.0, 1.0) as f32;
                    m.alpha = mode;
                }
            }
        }

        // Metalness and roughness: green and blue of one image.
        let (rough, metal) = (input!("inputs:roughness"), input!("inputs:metallic"));
        let (rough_image, metal_image) =
            (self.textured(stage, &rough), self.textured(stage, &metal));
        m.roughness = constant(&rough).and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
        m.metallic = constant(&metal).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        if rough_image.is_some() || metal_image.is_some() {
            let value = |v: f32| Fill::Value((v.clamp(0.0, 1.0) * 255.0).round() as u8);
            let g = rough_image
                .as_ref()
                .and_then(|i| self.fill(stage, i))
                .unwrap_or_else(|| value(m.roughness));
            let b = metal_image
                .as_ref()
                .and_then(|i| self.fill(stage, i))
                .unwrap_or_else(|| value(m.metallic));
            let wraps = rough_image.as_ref().or(metal_image.as_ref());
            if let Some(wraps) = wraps
                && let Some(t) = self.combined(
                    [Fill::Value(255), g, b, Fill::Value(255)],
                    wraps,
                    TextureRole::Data,
                )
            {
                m.metal_texture = Some(t);
                m.roughness = 1.0;
                m.metallic = 1.0;
                if uv.is_empty() {
                    uv = wraps.uv.clone();
                }
            }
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
            let texture = if img.channel == "r" {
                self.texture(stage, &img, TextureRole::Data)
            } else {
                // Occlusion is read from red: bring the channel there.
                self.fill(stage, &img).and_then(|red| {
                    let rest = [Fill::Value(0), Fill::Value(0), Fill::Value(255)];
                    let [g, b, a] = rest;
                    self.combined([red, g, b, a], &img, TextureRole::Data)
                })
            };
            if let Some(texture) = texture {
                m.shadow = Some(Shadow {
                    texture,
                    strength: 1.0,
                });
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
