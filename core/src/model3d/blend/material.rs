//! Blender materials as the viewer's materials: the viewport colour, or the Principled BSDF of the
//! node tree with the values it holds and the image textures linked straight into it.
//!
//! Only a direct link counts: a texture behind a colour ramp, a mix or a mapping node is not
//! followed, because that would be running Blender's shader graph.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::resource;
use super::super::scene::{
    AlphaMode, Material, Relief, Texture, TextureRef, TextureRole, TextureSource, Warning, Wrap,
};
use super::file::{File, Rec};

/// The materials of a scene as they are met.
pub(crate) struct Materials<'f, 'a> {
    file: &'f File<'a>,
    base_dir: Option<&'f Path>,
    pub list: Vec<Material>,
    /// Whether the material shows the vertex colours.
    pub vertex_colors: Vec<bool>,
    pub textures: Vec<Texture>,
    pub warnings: Vec<Warning>,
    by_address: HashMap<u64, Option<u32>>,
    by_image: HashMap<(u64, u8, u8), Option<u32>>,
}

/// Largest packed image taken.
const PACKED_LIMIT: usize = 256 << 20;

fn id_name(rec: &Rec) -> String {
    let name = rec
        .sub("id")
        .map(|id| id.string("name"))
        .unwrap_or_default();
    name.get(2..).unwrap_or("").to_owned()
}

/// A socket's number, `None` when it holds another kind of value.
fn socket_float(socket: &Rec) -> Option<f32> {
    let value = socket.target("default_value")?;
    (value.type_name() == "bNodeSocketValueFloat")
        .then(|| value.f32("value"))
        .flatten()
}

fn socket_color(socket: &Rec) -> Option<[f32; 4]> {
    let value = socket.target("default_value")?;
    (value.type_name() == "bNodeSocketValueRGBA")
        .then(|| value.f32s::<4>("value"))
        .flatten()
}

/// The input sockets of a node by name, with their addresses.
struct Inputs<'f, 'a>(Vec<(u64, Rec<'f, 'a>, String)>);

impl<'f, 'a> Inputs<'f, 'a> {
    fn of(node: &Rec<'f, 'a>) -> Self {
        Inputs(
            node.list_addr("inputs")
                .into_iter()
                .map(|(addr, rec)| {
                    let name = rec.string("name");
                    (addr, rec, name)
                })
                .collect(),
        )
    }

    fn get(&self, names: &[&str]) -> Option<&(u64, Rec<'f, 'a>, String)> {
        names.iter().find_map(|n| self.0.iter().find(|s| s.2 == *n))
    }
}

/// What a node tree offers around the Principled node.
struct Tree<'f, 'a> {
    file: &'f File<'a>,
    group: u32,
    /// `(to socket address, from node address)` of every link.
    links: Vec<(u64, u64)>,
}

impl<'f, 'a> Tree<'f, 'a> {
    fn node_into(&self, socket: u64) -> Option<Rec<'f, 'a>> {
        let from = self.links.iter().find(|l| l.0 == socket)?.1;
        self.file.rec(from, self.group)
    }
}

impl<'f, 'a> Materials<'f, 'a> {
    pub fn new(file: &'f File<'a>, base_dir: Option<&'f Path>) -> Self {
        Self {
            file,
            base_dir,
            list: Vec::new(),
            vertex_colors: Vec::new(),
            textures: Vec::new(),
            warnings: Vec::new(),
            by_address: HashMap::new(),
            by_image: HashMap::new(),
        }
    }

    /// The scene material for the material at `address` (`None`: the default material).
    pub fn get(&mut self, address: u64) -> Option<u32> {
        if let Some(&known) = self.by_address.get(&address) {
            return known;
        }
        let made = self.file.id_rec(address, "Material").map(|m| {
            let (material, colors) = self.convert(&m);
            self.list.push(material);
            self.vertex_colors.push(colors);
            self.list.len() as u32 - 1
        });
        self.by_address.insert(address, made);
        made
    }

    fn convert(&mut self, m: &Rec<'f, 'a>) -> (Material, bool) {
        let mut out = Material {
            name: id_name(m),
            base_color: [
                m.f32("r").unwrap_or(0.8),
                m.f32("g").unwrap_or(0.8),
                m.f32("b").unwrap_or(0.8),
                1.0,
            ],
            metallic: m.f32("metallic").unwrap_or(0.0),
            roughness: m.f32("roughness").unwrap_or(0.5),
            double_sided: m.int("blend_flag") & 2 == 0,
            ..Material::default()
        };
        let mut colors = false;
        if m.int("use_nodes") != 0
            && let Some(tree) = m.target("nodetree")
        {
            colors = self.principled(&tree, &mut out);
        }
        (out, colors)
    }

    /// Takes the values of the Principled node feeding the output (else the first one) into `out`.
    /// True when its base colour comes from a vertex colour node.
    fn principled(&mut self, tree: &Rec<'f, 'a>, out: &mut Material) -> bool {
        let nodes = tree.list_addr("nodes");
        let links = tree
            .list("links")
            .iter()
            .map(|l| (l.ptr("tosock"), l.ptr("fromnode")))
            .collect();
        let view = Tree {
            file: self.file,
            group: tree.group,
            links,
        };
        let kind = |n: &Rec| n.string("idname");
        let principled = |n: &&(u64, Rec<'f, 'a>)| kind(&n.1) == "ShaderNodeBsdfPrincipled";
        // The shader the material output takes its surface from.
        let from_output = nodes
            .iter()
            .filter(|n| kind(&n.1) == "ShaderNodeOutputMaterial")
            .find_map(|n| {
                let inputs = Inputs::of(&n.1);
                let surface = inputs.get(&["Surface"])?;
                view.node_into(surface.0)
            })
            .filter(|n| kind(n) == "ShaderNodeBsdfPrincipled");
        let node = from_output.or_else(|| nodes.iter().find(principled).map(|n| n.1));
        let Some(node) = node else {
            return false;
        };
        let inputs = Inputs::of(&node);
        let float = |names: &[&str]| inputs.get(names).and_then(|s| socket_float(&s.1));
        let color = |names: &[&str]| inputs.get(names).and_then(|s| socket_color(&s.1));
        if let Some(c) = color(&["Base Color"]) {
            out.base_color = [c[0], c[1], c[2], out.base_color[3]];
        }
        out.metallic = float(&["Metallic"]).unwrap_or(out.metallic);
        out.roughness = float(&["Roughness"]).unwrap_or(out.roughness);
        let alpha = float(&["Alpha"]).unwrap_or(1.0);
        out.base_color[3] = alpha.clamp(0.0, 1.0);
        if alpha < 1.0 && out.base_color[3] < 1.0 {
            out.alpha = AlphaMode::Blend;
        }
        // Blender 4.0 renamed the emission input and moved its strength to a socket of its own.
        let strength = float(&["Emission Strength"]).unwrap_or(1.0);
        if let Some(c) = color(&["Emission Color", "Emission"]) {
            out.emissive = [c[0] * strength, c[1] * strength, c[2] * strength];
        }

        let mut vertex_colors = false;
        if let Some(socket) = inputs.get(&["Base Color"])
            && let Some(from) = view.node_into(socket.0)
        {
            match kind(&from).as_str() {
                "ShaderNodeTexImage" => {
                    out.base_color_texture = self.image(&from, TextureRole::Color);
                }
                "ShaderNodeVertexColor" | "ShaderNodeAttribute" => vertex_colors = true,
                _ => {}
            }
        }
        if let Some(socket) = inputs.get(&["Emission Color", "Emission"])
            && let Some(from) = view.node_into(socket.0)
            && kind(&from) == "ShaderNodeTexImage"
            && out.emissive != [0.0; 3]
        {
            out.glow_texture = self.image(&from, TextureRole::Glow);
        }
        // A normal map node fed by an image.
        if let Some(socket) = inputs.get(&["Normal"])
            && let Some(map) = view.node_into(socket.0)
            && kind(&map) == "ShaderNodeNormalMap"
        {
            let map_inputs = Inputs::of(&map);
            let strength = map_inputs
                .get(&["Strength"])
                .and_then(|s| socket_float(&s.1))
                .unwrap_or(1.0);
            if let Some(color) = map_inputs.get(&["Color"])
                && let Some(from) = view.node_into(color.0)
                && kind(&from) == "ShaderNodeTexImage"
                && let Some(texture) = self.image(&from, TextureRole::Normal)
            {
                out.relief = Some(Relief {
                    texture,
                    scale: strength,
                });
            }
        }
        vertex_colors
    }

    /// The texture of an image node, made on first use.
    fn image(&mut self, node: &Rec<'f, 'a>, role: TextureRole) -> Option<TextureRef> {
        let image_ptr = node.ptr("id");
        let image = node.target_of("id", "Image");
        let extension = node.target("storage").map_or(0, |s| s.int("extension"));
        let wrap = match extension {
            0 => Wrap::Repeat,
            3 => Wrap::Mirror,
            _ => Wrap::Clamp,
        };
        let role_key = match role {
            TextureRole::Color => 0,
            TextureRole::Glow => 1,
            TextureRole::Normal => 2,
            _ => 3,
        };
        let key = (image_ptr, role_key, extension as u8);
        let made = match self.by_image.get(&key) {
            Some(&known) => known,
            None => {
                let made = image.and_then(|i| self.source(&i)).map(|source| {
                    self.textures.push(Texture {
                        source,
                        wrap_s: wrap,
                        wrap_t: wrap,
                        role,
                    });
                    self.textures.len() as u32 - 1
                });
                self.by_image.insert(key, made);
                made
            }
        };
        made.map(|texture| TextureRef {
            texture,
            transform: None,
        })
    }

    /// The pixels of an `Image`: its packed file, else the file it names next to the `.blend`.
    fn source(&mut self, image: &Rec<'f, 'a>) -> Option<TextureSource> {
        // Only an image from a file has pixels to read (not a generated one, a movie or a render).
        if image.int("source") != 1 {
            return None;
        }
        let packed = image
            .list("packedfiles")
            .first()
            .and_then(|p| p.target("packedfile"))
            .or_else(|| image.target("packedfile"));
        if let Some(packed) = packed {
            let size = usize::try_from(packed.int("size")).ok()?;
            let bytes = packed.bytes("data")?;
            if size == 0 || size > bytes.len() || size > PACKED_LIMIT {
                return None;
            }
            return Some(TextureSource::Embedded {
                bytes: Arc::from(&bytes[..size]),
                mime: None,
            });
        }
        let name = image.string("name");
        let relative = name.strip_prefix("//").unwrap_or(&name);
        let path: PathBuf = resource::resolve(self.base_dir?, relative)?;
        if resource::is_file(&path) {
            Some(TextureSource::File(path))
        } else {
            self.warnings.push(Warning::MissingFile(path));
            None
        }
    }
}
