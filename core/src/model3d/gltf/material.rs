//! Materials, textures and the images they name. Images are not decoded here.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ::gltf::json::texture::WrappingMode;
use ::gltf::json::validation::Checked;
use ::gltf::json::{self, material::AlphaMode as JsonAlpha};

use super::super::mesh::MeshBuild;
use super::super::resource;
use super::super::scene::{
    AlphaMode, Material, Texture, TextureRef, TextureSource, TextureTransform, Warning, Wrap,
};
use super::accessor::Ctx;
use super::uri::{self, Uri};

/// What was left out, counted so that one warning covers all of it.
#[derive(Default)]
struct Skips {
    other_uv_set: usize,
    bad_images: usize,
}

struct Textures<'c, 'a> {
    ctx: &'c Ctx<'a>,
    base_dir: Option<&'c Path>,
    /// glTF texture index → index in the scene, `None` when the texture cannot be used.
    textures: HashMap<usize, Option<u32>>,
    images: HashMap<usize, Option<TextureSource>>,
    skips: Skips,
}

impl Textures<'_, '_> {
    fn image(&mut self, index: usize, out: &mut MeshBuild) -> Option<TextureSource> {
        if let Some(cached) = self.images.get(&index) {
            return cached.clone();
        }
        let source = self.load_image(index, out);
        if source.is_none() {
            self.skips.bad_images += 1;
        }
        self.images.insert(index, source.clone());
        source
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

    fn texture(&mut self, index: usize, out: &mut MeshBuild) -> Option<u32> {
        if let Some(cached) = self.textures.get(&index) {
            return *cached;
        }
        let made = self.make_texture(index, out);
        self.textures.insert(index, made);
        made
    }

    fn make_texture(&mut self, index: usize, out: &mut MeshBuild) -> Option<u32> {
        let root = self.ctx.root;
        let t = root.textures.get(index)?;
        let source = self.image(t.source.value(), out)?;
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
        });
        Some(out.textures.len() as u32 - 1)
    }

    fn reference(&mut self, info: &json::texture::Info, out: &mut MeshBuild) -> Option<TextureRef> {
        let transform = info
            .extensions
            .as_ref()
            .and_then(|e| e.texture_transform.as_ref());
        if transform
            .and_then(|t| t.tex_coord)
            .unwrap_or(info.tex_coord)
            != 0
        {
            self.skips.other_uv_set += 1;
            return None;
        }
        let texture = self.texture(info.index.value(), out)?;
        Some(TextureRef {
            texture,
            transform: transform.map(|t| TextureTransform {
                offset: t.offset.0,
                rotation: t.rotation.0,
                scale: t.scale.0,
            }),
        })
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
            .and_then(|info| textures.reference(info, out));
        out.materials.push(Material {
            name: m.name.clone().unwrap_or_default(),
            base_color: pbr.base_color_factor.0,
            base_color_texture,
            alpha,
            double_sided: m.double_sided,
            unlit: m.extensions.as_ref().is_some_and(|e| e.unlit.is_some()),
            metallic: pbr.metallic_factor.0,
            roughness: pbr.roughness_factor.0,
            // The factor scales the emissive texture, which is not read: alone it would light the
            // whole surface instead of the parts the texture picks.
            emissive: match m.emissive_texture {
                Some(_) => [0.0; 3],
                None => m.emissive_factor.0,
            },
        });
    }
    let Skips {
        other_uv_set,
        bad_images,
    } = textures.skips;
    for (count, what) in [
        (
            other_uv_set,
            "base colour textures on a UV set other than 0",
        ),
        (bad_images, "images that cannot be read"),
    ] {
        if count > 0 {
            out.warnings.push(Warning::Skipped {
                what: what.into(),
                count,
            });
        }
    }
}
