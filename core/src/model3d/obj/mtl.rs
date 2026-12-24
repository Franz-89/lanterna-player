//! MTL material libraries: the subset that maps onto [`Material`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::model3d::color::srgb_to_linear;
use crate::model3d::resource::{self, MTL_LIMIT};
use crate::model3d::scan::{Cursor, parse_f32};
use crate::model3d::scene::{
    AlphaMode, Material, Relief, Texture, TextureRef, TextureRole, TextureSource, Warning, Wrap,
    roughness_from_shininess,
};

/// Libraries read per model; more are left out with a warning.
const MAX_LIBRARIES: usize = 16;
/// Colour textures per model, and the textures of the other roles (relief, glow): a model that
/// fills the first still gets its relief and glow, and the other way round.
const MAX_COLOR_TEXTURES: usize = 1024;
const MAX_OTHER_TEXTURES: usize = 1024;
/// Materials over all libraries.
const MAX_MATERIALS: usize = 1 << 16;

/// The materials of every library an OBJ names, in the order the libraries were listed.
#[derive(Default)]
pub(super) struct Libraries {
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    /// Material name to index in `materials`; the first definition of a name wins.
    pub by_name: HashMap<String, u32>,
    pub warnings: Vec<Warning>,
    texture_index: HashMap<(PathBuf, bool, RoleKey), u32>,
    missing: HashSet<PathBuf>,
    /// What was left out because of a limit.
    left_out: LeftOut,
    color_textures: usize,
    other_textures: usize,
}

/// The role of a texture as a hashable key: the kind and the bits of a bump strength.
type RoleKey = (u8, u32);

fn role_key(role: TextureRole) -> RoleKey {
    match role {
        TextureRole::Color => (0, 0),
        TextureRole::Glow => (1, 0),
        TextureRole::Data => (2, 0),
        TextureRole::Normal => (3, 0),
        TextureRole::Bump { strength } => (4, strength.to_bits()),
    }
}

#[derive(Default)]
struct LeftOut {
    libraries: usize,
    textures: usize,
    materials: usize,
}

/// Names the `mtllib` text lists. A name ends at a token that ends in `.mtl`, so both
/// `a.mtl b.mtl` (two files) and `my materials.mtl` (one file with a space) work; text after the
/// last `.mtl` is one more name.
pub(super) fn library_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut current = String::new();
    for token in text.split_whitespace() {
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(token);
        if token.to_ascii_lowercase().ends_with(".mtl") {
            names.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        names.push(current);
    }
    names
}

impl Libraries {
    /// Reads the libraries named by the `mtllib` lines. A missing or unreadable file is a warning.
    pub fn load(mtllib_lines: &[Vec<u8>], base: &Path) -> Self {
        let mut out = Self::default();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut read = 0;
        for line in mtllib_lines {
            for name in library_names(&String::from_utf8_lossy(line)) {
                let Some(path) = resource::resolve(base, &name) else {
                    continue;
                };
                if !seen.insert(path.clone()) {
                    continue;
                }
                if read >= MAX_LIBRARIES {
                    out.left_out.libraries += 1;
                    continue;
                }
                read += 1;
                match resource::read(&path, MTL_LIMIT) {
                    Ok(bytes) => out.parse(&bytes, base),
                    Err(_) => out.missing(path),
                }
            }
        }
        out.finish();
        out
    }

    fn missing(&mut self, path: PathBuf) {
        if self.missing.insert(path.clone()) {
            self.warnings.push(Warning::MissingFile(path));
        }
    }

    fn finish(&mut self) {
        let LeftOut {
            libraries,
            textures,
            materials,
        } = self.left_out;
        for (count, what) in [
            (libraries, "material libraries over the limit"),
            (textures, "textures over the limit"),
            (materials, "materials over the limit"),
        ] {
            if count > 0 {
                self.warnings.push(Warning::Skipped {
                    what: what.into(),
                    count,
                });
            }
        }
    }

    fn texture(&mut self, text: &str, clamp: bool, role: TextureRole, base: &Path) -> Option<u32> {
        let path = resource::resolve(base, text)?;
        let key = (path.clone(), clamp, role_key(role));
        if let Some(&i) = self.texture_index.get(&key) {
            return Some(i);
        }
        let is_color = role == TextureRole::Color;
        let (used, cap) = if is_color {
            (&mut self.color_textures, MAX_COLOR_TEXTURES)
        } else {
            (&mut self.other_textures, MAX_OTHER_TEXTURES)
        };
        if *used >= cap {
            self.left_out.textures += 1;
            return None;
        }
        *used += 1;
        if !resource::is_file(&path) {
            self.missing(path.clone());
        }
        let wrap = if clamp { Wrap::Clamp } else { Wrap::Repeat };
        let i = self.textures.len() as u32;
        self.textures.push(Texture {
            source: TextureSource::File(path.clone()),
            wrap_s: wrap,
            wrap_t: wrap,
            role,
        });
        self.texture_index.insert(key, i);
        Some(i)
    }

    /// Parses one library; its textures resolve against `base`.
    ///
    /// - `Kd` base colour (0.8 grey when neither `Kd` nor `map_Kd` is given), `Ke` emissive.
    /// - `d` is the alpha, `Tr` its inverse; below 1 the material blends.
    /// - `Ns` (shininess) becomes `roughness = sqrt(2 / (Ns + 2))`: 0 is fully rough, 1000 is 0.045.
    /// - `illum 0` (constant colour) makes the material unlit.
    /// - `map_Kd`, `map_Ke` (glow; a missing `Ke` means white), `norm` (normal map), `map_bump` and
    ///   `bump` (a height map or, as Blender writes them, a normal map; `-bm` is the strength): options
    ///   (`-s`, `-o`, ...) are skipped, `-clamp on` clamps the texture, the rest of the line is the
    ///   file name (spaces allowed).
    fn parse(&mut self, bytes: &[u8], base: &Path) {
        struct Current {
            material: Material,
            has_color: bool,
        }
        let mut current: Option<Current> = None;
        let flush = |this: &mut Self, cur: Option<Current>| {
            if let Some(mut c) = cur {
                if this.materials.len() >= MAX_MATERIALS {
                    this.left_out.materials += 1;
                    return;
                }
                if !c.has_color && c.material.base_color_texture.is_none() {
                    c.material.base_color[..3].copy_from_slice(&[0.8; 3]);
                }
                // `map_Ke` without a `Ke` (or with a black one) means the texture alone.
                if c.material.glow_texture.is_some() && c.material.emissive == [0.0; 3] {
                    c.material.emissive = [1.0; 3];
                }
                let index = this.materials.len() as u32;
                this.by_name.entry(c.material.name.clone()).or_insert(index);
                this.materials.push(c.material);
            }
        };
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        for line in bytes.split(|&b| b == b'\n') {
            let mut cur = Cursor::new(line);
            let key = cur.word();
            if key.is_empty() || key[0] == b'#' {
                continue;
            }
            if key.eq_ignore_ascii_case(b"newmtl") {
                let name = String::from_utf8_lossy(cur.rest()).into_owned();
                let previous = current.take();
                flush(self, previous);
                current = Some(Current {
                    material: Material {
                        name,
                        ..Material::default()
                    },
                    has_color: false,
                });
                continue;
            }
            let Some(c) = current.as_mut() else {
                continue;
            };
            let m = &mut c.material;
            let key = key.to_ascii_lowercase();
            match key.as_slice() {
                b"kd" => {
                    if let Some(rgb) = srgb_triple(&mut cur) {
                        m.base_color[..3].copy_from_slice(&rgb);
                        c.has_color = true;
                    }
                }
                b"ke" => {
                    if let Some(rgb) = srgb_triple(&mut cur) {
                        m.emissive = rgb;
                    }
                }
                b"d" | b"tr" => {
                    let mut first = cur.word();
                    if first == b"-halo" {
                        first = cur.word();
                    }
                    if let Some(v) = parse_f32(first).filter(|v| v.is_finite()) {
                        let alpha = if key == b"tr" { 1.0 - v } else { v }.clamp(0.0, 1.0);
                        m.base_color[3] = alpha;
                        m.alpha = if alpha < 1.0 {
                            AlphaMode::Blend
                        } else {
                            AlphaMode::Opaque
                        };
                    }
                }
                b"ns" => {
                    if let Some(ns) = cur.float().filter(|v| v.is_finite()) {
                        m.roughness = roughness_from_shininess(ns);
                    }
                }
                b"illum" => m.unlit = cur.int() == Some(0),
                b"map_kd" | b"map_ke" | b"norm" | b"map_bump" | b"bump" => {
                    let mut options = MapOptions::default();
                    let name = skip_map_options(cur.rest(), &mut options);
                    if name.is_empty() {
                        continue;
                    }
                    let text = String::from_utf8_lossy(name).into_owned();
                    let role = match key.as_slice() {
                        b"map_kd" => TextureRole::Color,
                        b"map_ke" => TextureRole::Glow,
                        b"norm" => TextureRole::Normal,
                        _ => TextureRole::Bump {
                            strength: options.bump_multiplier.unwrap_or(1.0),
                        },
                    };
                    let reference = self
                        .texture(&text, options.clamp, role, base)
                        .map(|texture| TextureRef {
                            texture,
                            transform: None,
                        });
                    let m = &mut c.material;
                    match role {
                        TextureRole::Color => m.base_color_texture = reference,
                        TextureRole::Glow => m.glow_texture = reference,
                        // A bump map never replaces a normal map the material names.
                        TextureRole::Bump { .. } if m.relief.is_some() => {}
                        _ => {
                            m.relief = reference.map(|texture| Relief {
                                texture,
                                scale: 1.0,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        flush(self, current);
    }
}

/// How many numeric values follow each option of a `map_*` statement (at most).
fn option_values(option: &[u8]) -> Option<(usize, bool)> {
    Some(match option {
        b"-s" | b"-o" | b"-t" => (3, true),
        b"-mm" => (2, true),
        b"-bm" | b"-texres" => (1, true),
        b"-clamp" | b"-blendu" | b"-blendv" | b"-cc" | b"-imfchan" | b"-type" => (1, false),
        _ => return None,
    })
}

/// What the options of a `map_*` statement say.
#[derive(Default)]
struct MapOptions {
    /// `-clamp on`.
    clamp: bool,
    /// `-bm`, the strength of a bump map.
    bump_multiplier: Option<f32>,
}

/// The file name of a `map_*` statement after its options; fills `options`.
fn skip_map_options<'a>(rest: &'a [u8], options: &mut MapOptions) -> &'a [u8] {
    let mut cur = Cursor::new(rest);
    loop {
        let mut look = cur;
        let word = look.word();
        let lower = word.to_ascii_lowercase();
        let Some((count, numbers)) = option_values(&lower) else {
            return cur.rest();
        };
        cur = look;
        for _ in 0..count {
            let mut look = cur;
            let value = look.word();
            let numeric = parse_f32(value).is_some();
            if !numbers {
                if lower == b"-clamp" {
                    options.clamp = value.eq_ignore_ascii_case(b"on");
                }
                cur = look;
            } else if numeric {
                if lower == b"-bm" {
                    options.bump_multiplier = parse_f32(value).filter(|v| v.is_finite());
                }
                cur = look;
            } else {
                break;
            }
        }
    }
}

/// Three colour components of a statement: sRGB in the file, linear in the material. Values
/// outside 0..1 are clamped; a missing or non-finite value drops the whole statement.
fn srgb_triple(cur: &mut Cursor) -> Option<[f32; 3]> {
    let mut out = [0.0; 3];
    for c in &mut out {
        let v = cur.float().filter(|v| v.is_finite())?;
        *c = srgb_to_linear(v);
    }
    Some(out)
}
