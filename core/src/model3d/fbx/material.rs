//! FBX materials and textures as scene materials. ufbx has already mapped every shading model
//! (Lambert, Phong, Blender, Standard Surface, Max Physical, glTF, ...) onto its PBR maps, so this
//! reads those; plain Phong keeps the shininess to roughness rule of MTL.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ufbx::{MaterialMap, ShaderType, Texture as FbxTexture, TextureType, WrapMode};

use super::super::color::srgb_to_linear;
use super::super::resource;
use super::super::scene::{
    AlphaMode, Material, Relief, Shadow, Texture, TextureRef, TextureRole, TextureSource,
    TextureTransform, Warning, Wrap, roughness_from_shininess,
};

/// Textures one model may name; more are left out with a warning.
const MAX_TEXTURES: usize = 4096;

/// Builds the scene's materials and textures as the meshes ask for them.
pub(super) struct Converter<'a> {
    base: Option<&'a Path>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub warnings: Vec<Warning>,
    by_material: HashMap<u32, u32>,
    by_texture: HashMap<(u32, u8, u32), Option<u32>>,
    missing: HashSet<PathBuf>,
    /// The folders a bare texture name is looked for in, listed on first use.
    folders: Option<Vec<PathBuf>>,
    separate_metal: usize,
    over_limit: usize,
}

fn rgb(m: &MaterialMap) -> Option<[f32; 3]> {
    m.has_value.then(|| {
        let v = m.value_vec4;
        [v.x as f32, v.y as f32, v.z as f32]
    })
}

fn real(m: &MaterialMap) -> Option<f32> {
    (m.has_value && m.value_vec4.x.is_finite()).then_some(m.value_vec4.x as f32)
}

/// The last component of a name written with `\` or `/`.
fn file_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn role_key(role: TextureRole) -> (u8, u32) {
    match role {
        TextureRole::Color => (0, 0),
        TextureRole::Glow => (1, 0),
        TextureRole::Data => (2, 0),
        TextureRole::Normal => (3, 0),
        TextureRole::Bump { strength } => (4, strength.to_bits()),
    }
}

fn wrap(mode: WrapMode) -> Wrap {
    match mode {
        WrapMode::Repeat => Wrap::Repeat,
        WrapMode::Clamp => Wrap::Clamp,
    }
}

impl<'a> Converter<'a> {
    pub fn new(base: Option<&'a Path>) -> Self {
        Self {
            base,
            materials: Vec::new(),
            textures: Vec::new(),
            warnings: Vec::new(),
            by_material: HashMap::new(),
            by_texture: HashMap::new(),
            missing: HashSet::new(),
            folders: None,
            separate_metal: 0,
            over_limit: 0,
        }
    }

    /// The warnings that count what was left out.
    pub fn finish(&mut self) {
        for (count, what) in [
            (
                self.separate_metal,
                "metalness or roughness textures that are not one image",
            ),
            (self.over_limit, "textures over the limit"),
        ] {
            if count > 0 {
                self.warnings.push(Warning::Skipped {
                    what: what.into(),
                    count,
                });
            }
        }
    }

    /// The scene index of a material, converting it the first time.
    pub fn material(&mut self, m: &ufbx::Material) -> u32 {
        let id = m.element.typed_id;
        if let Some(&i) = self.by_material.get(&id) {
            return i;
        }
        let converted = self.convert(m);
        let i = self.materials.len() as u32;
        self.materials.push(converted);
        self.by_material.insert(id, i);
        i
    }

    fn convert(&mut self, m: &ufbx::Material) -> Material {
        let (pbr, fbx) = (&m.pbr, &m.fbx);
        let mut out = Material {
            name: m.element.name.to_string(),
            ..Material::default()
        };
        let color_texture = self.map_texture(&pbr.base_color, TextureRole::Color);
        // A texture on the colour replaces the constant colour; the factor still applies.
        let factor = real(&pbr.base_factor).unwrap_or(1.0);
        match (color_texture, rgb(&pbr.base_color)) {
            // The factor multiplies the colour as stored (ufbx, Blender), then the result is decoded.
            (None, Some(c)) => {
                out.base_color = [
                    srgb_to_linear(c[0] * factor),
                    srgb_to_linear(c[1] * factor),
                    srgb_to_linear(c[2] * factor),
                    1.0,
                ];
            }
            (None, None) => out.base_color = [0.8 * factor, 0.8 * factor, 0.8 * factor, 1.0],
            (Some(_), _) => out.base_color = [factor, factor, factor, 1.0],
        }
        out.base_color_texture = color_texture;

        let alpha = self.opacity(m);
        if alpha < 1.0 {
            out.base_color[3] = alpha;
            out.alpha = AlphaMode::Blend;
        }

        let physical = m.features.pbr.enabled || m.shader_type == ShaderType::BlenderPhong;
        if physical {
            if let Some(r) = real(&pbr.roughness) {
                let glossy = m.features.roughness_as_glossiness.enabled;
                out.roughness = if glossy { 1.0 - r } else { r }.clamp(0.0, 1.0);
            }
            out.metallic = real(&pbr.metalness).unwrap_or(0.0).clamp(0.0, 1.0);
        } else if let Some(shininess) = real(&fbx.specular_exponent) {
            out.roughness = roughness_from_shininess(shininess);
        }
        out.metal_texture = self.metal_texture(m);

        out.relief = match self.map_texture(&pbr.normal_map, TextureRole::Normal) {
            Some(texture) => Some(Relief {
                texture,
                scale: 1.0,
            }),
            None => {
                let strength = real(&fbx.bump_factor).unwrap_or(1.0);
                self.map_texture(&fbx.bump, TextureRole::Bump { strength })
                    .map(|texture| Relief {
                        texture,
                        scale: 1.0,
                    })
            }
        };

        let glow = self.map_texture(&pbr.emission_color, TextureRole::Glow);
        let gain = real(&pbr.emission_factor).unwrap_or(1.0).max(0.0);
        out.emissive = match rgb(&pbr.emission_color) {
            // Multiplied as stored like the base colour; a gain over 1 is an intensity and
            // multiplies the decoded colour instead.
            Some(c) if gain <= 1.0 => c.map(|v| srgb_to_linear(v * gain)),
            Some(c) => c.map(|v| srgb_to_linear(v) * gain),
            None => [0.0; 3],
        };
        // A glow texture with no colour of its own shows as it is.
        if glow.is_some() && out.emissive == [0.0; 3] {
            out.emissive = [gain; 3];
        }
        out.glow_texture = glow;

        out.shadow = self
            .map_texture(&pbr.ambient_occlusion, TextureRole::Data)
            .map(|texture| Shadow {
                texture,
                strength: 1.0,
            });
        out.double_sided = m.features.double_sided.enabled;
        out.unlit = m.features.unlit.enabled;
        out
    }

    /// The opacity of a material: the PBR opacity when ufbx has one (Blender, glTF, Standard
    /// Surface), else the classic `Opacity` property, else the transparency of Lambert and Phong.
    /// That is the factor times the transparent colour, and the factor alone when there is no
    /// colour; exporters write a factor of 1 with a black colour (or none) on opaque surfaces, so a
    /// factor of 1 alone counts as opaque.
    fn opacity(&self, m: &ufbx::Material) -> f32 {
        let alpha = if let Some(a) = real(&m.pbr.opacity) {
            a
        } else if let Some(a) = m
            .element
            .props
            .find_prop("Opacity")
            .map(|p| p.value_vec4.x as f32)
            .filter(|a| a.is_finite())
        {
            a
        } else {
            let factor = real(&m.fbx.transparency_factor);
            let color = rgb(&m.fbx.transparency_color);
            let transparency = match (factor, color) {
                (f, Some(c)) => f.unwrap_or(1.0) * (c[0] + c[1] + c[2]) / 3.0,
                (Some(f), None) if f < 1.0 => f,
                _ => 0.0,
            };
            1.0 - transparency
        };
        alpha.clamp(0.0, 1.0)
    }

    /// Roughness in green and metalness in blue need one image; two images (or one alone) cannot
    /// be expressed, so the factors stand and the textures are counted as left out.
    fn metal_texture(&mut self, m: &ufbx::Material) -> Option<TextureRef> {
        let (rough, metal) = (&m.pbr.roughness, &m.pbr.metalness);
        let used = |map: &MaterialMap| map.texture.is_some() && map.texture_enabled;
        match (used(rough), used(metal)) {
            (false, false) => None,
            (true, true) if same_image(&rough.texture, &metal.texture) => {
                self.map_texture(metal, TextureRole::Data)
            }
            _ => {
                self.separate_metal += 1;
                None
            }
        }
    }

    /// The scene texture a material map names, with its transform. `None` for no texture, a
    /// disabled one or one that cannot be found.
    fn map_texture(&mut self, map: &MaterialMap, role: TextureRole) -> Option<TextureRef> {
        let texture = map.texture.as_ref().filter(|_| map.texture_enabled)?;
        let file = file_texture(texture)?;
        let index = self.texture(file, role)?;
        Some(TextureRef {
            texture: index,
            transform: transform_of(file),
        })
    }

    fn texture(&mut self, file: &FbxTexture, role: TextureRole) -> Option<u32> {
        let (kind, bits) = role_key(role);
        let key = (file.element.typed_id, kind, bits);
        if let Some(&cached) = self.by_texture.get(&key) {
            return cached;
        }
        let made = if self.textures.len() >= MAX_TEXTURES {
            self.over_limit += 1;
            None
        } else {
            self.source(file).map(|source| {
                self.textures.push(Texture {
                    source,
                    wrap_s: wrap(file.wrap_u),
                    wrap_t: wrap(file.wrap_v),
                    role,
                });
                self.textures.len() as u32 - 1
            })
        };
        self.by_texture.insert(key, made);
        made
    }

    /// Embedded bytes first, then the relative name, the stored name, and the bare file name in
    /// the folders FBX exporters use. A texture nobody finds is a missing file, not an error.
    fn source(&mut self, file: &FbxTexture) -> Option<TextureSource> {
        if !file.content.is_empty() {
            return Some(TextureSource::Embedded {
                bytes: Arc::from(&*file.content),
                mime: None,
            });
        }
        let base = self.base?;
        let names: Vec<&str> = [
            &*file.relative_filename,
            &*file.filename,
            &*file.absolute_filename,
        ]
        .into_iter()
        .filter(|n| !n.is_empty())
        .collect();
        let first = names.iter().find_map(|n| resource::resolve(base, n))?;
        for name in &names {
            if let Some(path) = resource::resolve(base, name).filter(|p| resource::is_file(p)) {
                return Some(TextureSource::File(path));
            }
        }
        let folders = self.folders.get_or_insert_with(|| side_folders(base));
        for name in &names {
            let bare = file_name(name);
            for folder in folders.iter() {
                // The bare name goes through the same rules as any other, so a drive prefix or a
                // stream suffix cannot leave the folder.
                if let Some(path) = resource::resolve(folder, bare).filter(|p| resource::is_file(p))
                {
                    return Some(TextureSource::File(path));
                }
            }
        }
        if self.missing.insert(first.clone()) {
            self.warnings.push(Warning::MissingFile(first));
        }
        None
    }
}

/// The folders a texture is looked for by its bare name: beside the model, `textures`, `../textures`
/// and the `<model>.fbm` folders FBX exporters unpack embedded media into.
fn side_folders(base: &Path) -> Vec<PathBuf> {
    let mut folders = vec![
        base.to_path_buf(),
        base.join("textures"),
        base.join("..").join("textures"),
    ];
    if let Ok(entries) = std::fs::read_dir(base) {
        folders.extend(
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("fbm")))
                .take(8),
        );
    }
    folders
}

/// The texture that holds an image: a file texture itself, the first file of a layered one.
fn file_texture(t: &FbxTexture) -> Option<&FbxTexture> {
    match t.type_ {
        TextureType::File => Some(t),
        TextureType::Layered => t.file_textures.iter().next().map(|v| &**v),
        _ => None,
    }
}

fn same_image(a: &Option<ufbx::Ref<FbxTexture>>, b: &Option<ufbx::Ref<FbxTexture>>) -> bool {
    match (
        a.as_ref().and_then(|t| file_texture(t)),
        b.as_ref().and_then(|t| file_texture(t)),
    ) {
        (Some(a), Some(b)) => a.element.typed_id == b.element.typed_id,
        _ => false,
    }
}

/// The UV transform of a texture when it is only a scale and an offset (a turned texture is drawn
/// untransformed). FBX has v up and the scene has v down, which moves the offset.
fn transform_of(t: &FbxTexture) -> Option<TextureTransform> {
    if !t.has_uv_transform {
        return None;
    }
    let m = t.uv_to_texture;
    let finite = [m.m00, m.m11, m.m03, m.m13].iter().all(|v| v.is_finite());
    if !finite || m.m01.abs() > 1e-6 || m.m10.abs() > 1e-6 {
        return None;
    }
    let (sx, sy, tx, ty) = (m.m00 as f32, m.m11 as f32, m.m03 as f32, m.m13 as f32);
    let identity = (sx - 1.0).abs() < 1e-6 && (sy - 1.0).abs() < 1e-6 && tx == 0.0 && ty == 0.0;
    (!identity).then_some(TextureTransform {
        offset: [tx, 1.0 - ty - sy],
        rotation: 0.0,
        scale: [sx, sy],
    })
}
