//! Materials, textures and the images they name. Images are not decoded here.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use ::gltf::json::texture::WrappingMode;
use ::gltf::json::validation::Checked;
use ::gltf::json::{self, material::AlphaMode as JsonAlpha};

use super::super::mesh::MeshBuild;
use super::super::resource;
use super::super::scene::{
    AlphaMode, Material, Relief, Shadow, Texture, TextureRef, TextureRole, TextureSource,
    TextureTransform, Warning, Wrap,
};
use super::accessor::Ctx;
use super::uri::{self, Uri};

/// What was left out, counted so that one warning covers all of it.
#[derive(Default)]
struct Skips {
    other_uv_set: usize,
    /// First-choice image of every texture that has no image that can be read.
    bad_images: HashSet<usize>,
}

/// The texture of one material slot as the file names it.
struct Named {
    index: usize,
    tex_coord: u32,
    transform: Option<TextureTransform>,
    role: TextureRole,
}

struct Textures<'c, 'a> {
    ctx: &'c Ctx<'a>,
    base_dir: Option<&'c Path>,
    /// glTF texture index and what it is used as → index in the scene, `None` when the texture
    /// cannot be used. One glTF texture used as colour and as data is two scene textures; a data
    /// texture two slots share (occlusion and roughness in one image) is one.
    textures: HashMap<(usize, u8), Option<u32>>,
    images: HashMap<usize, Option<TextureSource>>,
    skips: Skips,
}

/// A key for the role of a texture (only the glTF ones: colour, glow, data, normal).
fn role_key(role: TextureRole) -> u8 {
    match role {
        TextureRole::Color => 0,
        TextureRole::Glow => 1,
        TextureRole::Data => 2,
        TextureRole::Normal | TextureRole::Bump { .. } => 3,
    }
}

impl Textures<'_, '_> {
    fn image(&mut self, index: usize, out: &mut MeshBuild) -> Option<TextureSource> {
        if let Some(cached) = self.images.get(&index) {
            return cached.clone();
        }
        let source = self.load_image(index, out);
        self.images.insert(index, source.clone());
        source
    }

    /// The images of a texture that can be read, best first: the ones its extensions name (the
    /// formats the core decodes), then the plain `source`, which is the fallback for readers that
    /// know none. When one cannot be decoded later, the next is tried.
    fn texture_image(&mut self, t: &json::Texture, out: &mut MeshBuild) -> Option<TextureSource> {
        let extension = |name: &str| {
            let source = t.extensions.as_ref()?.others.get(name)?.get("source")?;
            usize::try_from(source.as_u64()?).ok()
        };
        let candidates = [
            extension("KHR_texture_basisu"),
            extension("EXT_texture_webp"),
            Some(t.source.value()),
        ];
        let mut found: Vec<TextureSource> = Vec::new();
        for source in candidates
            .into_iter()
            .flatten()
            .filter_map(|i| self.image(i, out))
        {
            if !found.contains(&source) {
                found.push(source);
            }
        }
        match found.len() {
            0 => {
                let first = candidates.into_iter().flatten().next().unwrap_or(0);
                self.skips.bad_images.insert(first);
                None
            }
            1 => found.pop(),
            _ => Some(TextureSource::Choice(found.into())),
        }
    }

    fn load_image(&self, index: usize, out: &mut MeshBuild) -> Option<TextureSource> {
        let image = self.ctx.root.images.get(index)?;
        let mime = image.mime_type.as_ref().map(|m| m.0.clone());
        if let Some(view) = image.buffer_view {
            let (bytes, _) = self.ctx.view_bytes(view).ok()?;
            return Some(TextureSource::Embedded {
                bytes: Arc::from(bytes),
                mime,
            });
        }
        match uri::parse(image.uri.as_deref()?, self.base_dir).ok()? {
            Uri::Data {
                mime: data_mime,
                bytes,
            } => Some(TextureSource::Embedded {
                bytes: Arc::from(bytes),
                mime: mime.or_else(|| data_mime.map(str::to_string)),
            }),
            Uri::File(path) => {
                if resource::is_file(&path) {
                    Some(TextureSource::File(path))
                } else {
                    out.warnings.push(Warning::MissingFile(path));
                    None
                }
            }
            Uri::Unsupported => None,
        }
    }

    fn texture(&mut self, index: usize, role: TextureRole, out: &mut MeshBuild) -> Option<u32> {
        let key = (index, role_key(role));
        if let Some(cached) = self.textures.get(&key) {
            return *cached;
        }
        let made = self.make_texture(index, role, out);
        self.textures.insert(key, made);
        made
    }

    fn make_texture(
        &mut self,
        index: usize,
        role: TextureRole,
        out: &mut MeshBuild,
    ) -> Option<u32> {
        let root = self.ctx.root;
        let t = root.textures.get(index)?;
        let source = self.texture_image(t, out)?;
        let sampler = t.sampler.and_then(|s| root.samplers.get(s.value()));
        let wrap = |w: Option<&Checked<WrappingMode>>| match w {
            Some(Checked::Valid(WrappingMode::ClampToEdge)) => Wrap::Clamp,
            Some(Checked::Valid(WrappingMode::MirroredRepeat)) => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        out.textures.push(Texture {
            source,
            wrap_s: wrap(sampler.map(|s| &s.wrap_s)),
            wrap_t: wrap(sampler.map(|s| &s.wrap_t)),
            role,
        });
        Some(out.textures.len() as u32 - 1)
    }

    fn reference(&mut self, named: Named, out: &mut MeshBuild) -> Option<TextureRef> {
        if named.tex_coord != 0 {
            self.skips.other_uv_set += 1;
            return None;
        }
        let texture = self.texture(named.index, named.role, out)?;
        Some(TextureRef {
            texture,
            transform: named.transform,
        })
    }
}

/// The `KHR_texture_transform` in the raw extensions of a normal or occlusion texture info (the
/// crate only types them for the other infos) and the UV set it may override.
fn raw_transform(
    extensions: Option<&serde_json::Map<String, serde_json::Value>>,
) -> (Option<TextureTransform>, Option<u32>) {
    let Some(t) = extensions.and_then(|e| e.get("KHR_texture_transform")) else {
        return (None, None);
    };
    let pair = |key: &str, default: [f32; 2]| {
        t.get(key)
            .and_then(|v| v.as_array())
            .filter(|a| a.len() == 2)
            .and_then(|a| Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32]))
            .unwrap_or(default)
    };
    let transform = TextureTransform {
        offset: pair("offset", [0.0, 0.0]),
        rotation: t.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        scale: pair("scale", [1.0, 1.0]),
    };
    let tex_coord = t.get("texCoord").and_then(|v| v.as_u64()).map(|n| n as u32);
    (Some(transform), tex_coord)
}

/// A texture info with its `KHR_texture_transform` and the UV set that extension may override.
fn named(info: &json::texture::Info, role: TextureRole) -> Named {
    let transform = info
        .extensions
        .as_ref()
        .and_then(|e| e.texture_transform.as_ref());
    Named {
        index: info.index.value(),
        tex_coord: transform
            .and_then(|t| t.tex_coord)
            .unwrap_or(info.tex_coord),
        transform: transform.map(|t| TextureTransform {
            offset: t.offset.0,
            rotation: t.rotation.0,
            scale: t.scale.0,
        }),
        role,
    }
}

/// Fills `out.materials` and `out.textures` from the document, one material per glTF material, in
/// the same order.
pub(super) fn convert(ctx: &Ctx, base_dir: Option<&Path>, out: &mut MeshBuild) {
    let mut textures = Textures {
        ctx,
        base_dir,
        textures: HashMap::new(),
        images: HashMap::new(),
        skips: Skips::default(),
    };
    for m in &ctx.root.materials {
        let pbr = &m.pbr_metallic_roughness;
        let alpha = match m.alpha_mode {
            Checked::Valid(JsonAlpha::Mask) => {
                AlphaMode::Mask(m.alpha_cutoff.as_ref().map_or(0.5, |c| c.0))
            }
            Checked::Valid(JsonAlpha::Blend) => AlphaMode::Blend,
            _ => AlphaMode::Opaque,
        };
        let base_color_texture = pbr
            .base_color_texture
            .as_ref()
            .and_then(|info| textures.reference(named(info, TextureRole::Color), out));
        let metal_texture = pbr
            .metallic_roughness_texture
            .as_ref()
            .and_then(|info| textures.reference(named(info, TextureRole::Data), out));
        // `KHR_materials_unlit` uses the base colour only: no emission.
        let unlit = m.extensions.as_ref().is_some_and(|e| e.unlit.is_some());
        let glow_texture = m
            .emissive_texture
            .as_ref()
            .filter(|_| !unlit)
            .and_then(|info| textures.reference(named(info, TextureRole::Glow), out));
        let relief = m.normal_texture.as_ref().and_then(|n| {
            let (transform, tex_coord) = raw_transform(n.extensions.as_ref().map(|e| &e.others));
            let named = Named {
                index: n.index.value(),
                tex_coord: tex_coord.unwrap_or(n.tex_coord),
                transform,
                role: TextureRole::Normal,
            };
            textures.reference(named, out).map(|texture| Relief {
                texture,
                scale: if n.scale.is_finite() { n.scale } else { 1.0 },
            })
        });
        let shadow = m.occlusion_texture.as_ref().and_then(|o| {
            let (transform, tex_coord) = raw_transform(o.extensions.as_ref().map(|e| &e.others));
            let named = Named {
                index: o.index.value(),
                tex_coord: tex_coord.unwrap_or(o.tex_coord),
                transform,
                role: TextureRole::Data,
            };
            textures.reference(named, out).map(|texture| Shadow {
                texture,
                strength: o.strength.0.clamp(0.0, 1.0),
            })
        });
        out.materials.push(Material {
            name: m.name.clone().unwrap_or_default(),
            base_color: pbr.base_color_factor.0,
            base_color_texture,
            alpha,
            double_sided: m.double_sided,
            unlit,
            metallic: pbr.metallic_factor.0,
            roughness: pbr.roughness_factor.0,
            emissive: if unlit { [0.0; 3] } else { m.emissive_factor.0 },
            relief,
            metal_texture,
            glow_texture,
            shadow,
        });
    }
    let Skips {
        other_uv_set,
        bad_images,
    } = textures.skips;
    for (count, what) in [
        (other_uv_set, "textures on a UV set other than 0"),
        (bad_images.len(), "images that cannot be read"),
    ] {
        if count > 0 {
            out.warnings.push(Warning::Skipped {
                what: what.into(),
                count,
            });
        }
    }
}
