//! 3D Manufacturing Format (`.3mf`): a ZIP package of XML parts, read by code of our own because
//! the generic readers are far slower on big meshes.
//!
//! - `zip.rs` reads the central directory and inflates parts under size limits; `xml.rs` scans tags
//!   and attributes; `model.rs` turns a model part into arrays (vertices and triangles go straight
//!   from the text to `Vec`s); `shape.rs` builds a mesh object with its colours and texture
//!   coordinates; `slicer.rs` reads the filament colours of Bambu and Orca projects.
//! - The start part comes from `_rels/.rels` (else `3D/3dmodel.model`). Production extension parts
//!   (`p:path`, written by Bambu Studio, OrcaSlicer and PrusaSlicer) are read in parallel.
//! - Build items and components are placed with their transforms (depth limit, cycles refused).
//!   Objects of type `other`, `support` and `solidsupport` are not drawn. Items with
//!   `printable="0"` are drawn: slicers show them (greyed) in the plate view.
//! - The file's Z axis is up. Normals are generated. Encrypted packages are unsupported; beam
//!   lattices, slices and volumetric data are ignored (a file with nothing else is unsupported).

mod model;
mod shape;
mod slicer;
mod xml;
use super::zip;

#[cfg(test)]
pub(super) mod tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use rayon::prelude::*;

use super::error::ModelError;
use super::format::ModelFormat;
use super::math::{IDENTITY, Mat4, multiply};
use super::mesh::{MAX_INDICES, MAX_VERTICES, MeshBuild};
use super::place::{Instance, Placement, assemble};
use super::resource::TEXTURE_LIMIT;
use super::scene::{
    Material, Scene, Texture, TextureRef, TextureRole, TextureSource, UpAxis, Warning, Wrap,
};
use super::zip::{ENTRY_LIMIT, Package, key};
use model::{Kind, Model, parse};
use shape::Built;
use slicer::Filaments;
use xml::{Event, Xml, text};

/// Components nested deeper than this are refused.
const MAX_COMPONENT_DEPTH: usize = 32;
/// Most placements of meshes, and most model parts of one package.
const MAX_PLACEMENTS: usize = 1 << 18;
const MAX_PARTS: usize = 4096;
/// Most objects the placement walk enters.
const MAX_VISITS: usize = 4 * MAX_PLACEMENTS;
const DEFAULT_PART: &str = "3D/3dmodel.model";
const CONTENT_TYPES: &str = "[Content_Types].xml";
const RELATIONSHIPS: &str = "_rels/.rels";

fn bad(message: impl Into<String>) -> ModelError {
    ModelError::malformed(message)
}

/// True when the bytes are a ZIP package that declares a 3MF model part. Another ZIP (a document,
/// a game archive) is not a 3MF.
pub(super) fn is_package(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"PK") {
        return false;
    }
    let Ok(package) = Package::open(bytes) else {
        return false;
    };
    package.contains(RELATIONSHIPS)
        && package
            .read(CONTENT_TYPES, 1 << 20)
            .ok()
            .flatten()
            .is_some_and(|t| t.windows(23).any(|w| w == b"3dmanufacturing-3dmodel"))
}

pub(super) fn load(bytes: &[u8]) -> Result<Scene, ModelError> {
    let package = Package::open(bytes)?;
    if package
        .names()
        .any(|n| n.to_ascii_lowercase().contains("keystore"))
    {
        return Err(ModelError::Unsupported("encrypted 3MF packages".into()));
    }
    let root = start_part(&package)?;
    let parts = read_parts(&package, &root)?;
    let filaments = Filaments::read(&package)?;
    let index: HashMap<&str, usize> = parts
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (name.as_str(), i))
        .collect();

    let mut build = MeshBuild::new(ModelFormat::ThreeMf, UpAxis::Z);
    let placed = Walk::new(&parts, &index).run(&mut build.warnings)?;
    let ignored: Vec<&'static str> = {
        let mut names: Vec<_> = parts
            .iter()
            .flat_map(|(_, m)| m.ignored.iter().map(|e| e.name()))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    };
    if placed.is_empty() {
        return Err(match ignored.first() {
            Some(name) => ModelError::Unsupported((*name).into()),
            None => ModelError::Empty,
        });
    }
    build.warnings.extend(
        ignored
            .iter()
            .map(|n| Warning::IgnoredExtension((*n).into())),
    );

    // Every distinct mesh object is built once, with the colour its slicer part gives it.
    let colour_of = |p: &Placed| {
        if filaments.is_empty() {
            None
        } else {
            filaments.color(p.object, Some(p.assembly))
        }
    };
    let mut keys: Vec<(usize, u32, Option<[u8; 4]>)> = placed
        .iter()
        .map(|p| (p.part, p.object, colour_of(p)))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let built: Vec<Result<Built, ModelError>> = keys
        .par_iter()
        .map(|&(part, object, color)| {
            let model = &parts[part].1;
            shape::build(model, &model.objects[&object], color)
        })
        .collect();
    let built: Vec<Built> = built.into_iter().collect::<Result<_, _>>()?;
    let by_key: HashMap<_, usize> = keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();

    let mut materials = Materials::new(&package, &parts);
    let scale = {
        let u = parts[0].1.unit;
        let mut m = IDENTITY;
        (m[0], m[5], m[10]) = (u, u, u);
        m
    };
    let instances: Vec<Instance> = placed
        .iter()
        .map(|p| {
            let built = &built[by_key[&(p.part, p.object, colour_of(p))]];
            let slots = std::iter::once(None)
                .chain(built.textures.iter().map(|&t| materials.get(p.part, t)))
                .collect();
            Instance {
                shape: &built.shape,
                placement: Placement::new(multiply(&scale, &p.matrix)),
                slots,
            }
        })
        .collect();
    assemble(&instances, &mut build)?;
    drop(instances);
    drop(built);
    materials.finish(&mut build);
    build.finish()
}

/// The start part: the target of the package's 3D model relationship, else the usual name.
fn start_part(package: &Package) -> Result<String, ModelError> {
    if let Some(rels) = package.read(RELATIONSHIPS, 1 << 20)? {
        let mut xml = Xml::new(&rels);
        while let Some(event) = xml.next()? {
            let (Event::Empty(tag) | Event::Start(tag)) = event else {
                continue;
            };
            let is_model = tag.get(b"Type").is_some_and(|t| t.ends_with(b"/3dmodel"));
            if is_model && let Some(target) = tag.get(b"Target") {
                let name = key(&super::resource::percent_decode(&text(target)));
                if package.contains(&name) {
                    return Ok(name);
                }
            }
        }
    }
    if package.contains(DEFAULT_PART) {
        return Ok(key(DEFAULT_PART));
    }
    Err(bad("the package has no model part"))
}

/// The start part and every part the production extension points to, parsed (the later ones in
/// parallel). The start part is first.
fn read_parts(package: &Package, root: &str) -> Result<Vec<(String, Model)>, ModelError> {
    let first = package
        .read(root, ENTRY_LIMIT)?
        .ok_or_else(|| bad("the package has no model part"))?;
    let mut parts = vec![(root.to_string(), parse(&first)?)];
    drop(first);
    let mut seen: HashSet<String> = HashSet::from([root.to_string()]);
    let mut from = 0;
    while from < parts.len() {
        let mut wanted: Vec<String> = Vec::new();
        for (_, model) in &parts[from..] {
            let paths = model.items.iter().filter_map(|i| i.path.as_ref()).chain(
                model
                    .objects
                    .values()
                    .flat_map(|o| o.components.iter().filter_map(|c| c.path.as_ref())),
            );
            for path in paths {
                if seen.insert(path.clone()) {
                    wanted.push(path.clone());
                }
            }
        }
        from = parts.len();
        if parts.len() + wanted.len() > MAX_PARTS {
            return Err(bad("the package has too many model parts"));
        }
        let mut texts: Vec<(String, Vec<u8>)> = Vec::new();
        for path in wanted {
            // A part the package does not have is left out; its components draw nothing.
            if let Some(bytes) = package.read(&path, ENTRY_LIMIT)? {
                texts.push((path, bytes));
            }
        }
        let parsed: Vec<Result<(String, Model), ModelError>> = texts
            .into_par_iter()
            .map(|(path, bytes)| parse(&bytes).map(|m| (path, m)))
            .collect();
        for part in parsed {
            parts.push(part?);
        }
    }
    Ok(parts)
}

/// One mesh object placed once.
struct Placed {
    part: usize,
    object: u32,
    /// The build item's object, whose slicer settings the parts fall back to.
    assembly: u32,
    matrix: Mat4,
}

struct Walk<'a> {
    parts: &'a [(String, Model)],
    index: &'a HashMap<&'a str, usize>,
    cost: HashMap<(usize, u32), [usize; 2]>,
    out: Vec<Placed>,
    missing: usize,
    visits: usize,
}

impl<'a> Walk<'a> {
    fn new(parts: &'a [(String, Model)], index: &'a HashMap<&'a str, usize>) -> Self {
        Self {
            parts,
            index,
            cost: HashMap::new(),
            out: Vec::new(),
            missing: 0,
            visits: 0,
        }
    }

    fn part_of(&self, from: usize, path: &Option<String>) -> Option<usize> {
        match path {
            Some(p) => self.index.get(p.as_str()).copied(),
            None => Some(from),
        }
    }

    /// Vertices and indices one placement of an object adds, children included; refuses cycles
    /// and deep nesting, and stops as soon as a limit is passed.
    fn cost(
        &mut self,
        part: usize,
        object: u32,
        visiting: &mut Vec<(usize, u32)>,
    ) -> Result<[usize; 2], ModelError> {
        if let Some(&c) = self.cost.get(&(part, object)) {
            return Ok(c);
        }
        if visiting.contains(&(part, object)) {
            return Err(bad("components contain themselves"));
        }
        if visiting.len() >= MAX_COMPONENT_DEPTH {
            return Err(bad("components are nested too deeply"));
        }
        let parts = self.parts;
        let Some(o) = parts[part].1.objects.get(&object) else {
            return Ok([0, 0]);
        };
        if o.kind == Kind::Hidden {
            // Not drawn, and its components are not walked.
            self.cost.insert((part, object), [0, 0]);
            return Ok([0, 0]);
        }
        let mut total = match (&o.mesh, o.kind) {
            (Some(m), Kind::Model | Kind::Surface) => [
                m.vertices.len().max(m.indices.len() / 3 * 3),
                m.indices.len(),
            ],
            _ => [0, 0],
        };
        // Only a mesh with triangles counts: a shape of vertices alone draws nothing.
        if total[1] == 0 {
            total = [0, 0];
        }
        visiting.push((part, object));
        let children: Vec<(usize, u32)> = o
            .components
            .iter()
            .filter_map(|c| Some((self.part_of(part, &c.path)?, c.object)))
            .collect();
        for (p, id) in children {
            let c = self.cost(p, id, visiting)?;
            total = [total[0].saturating_add(c[0]), total[1].saturating_add(c[1])];
            if total[0] > MAX_VERTICES || total[1] > MAX_INDICES {
                return Err(bad("the model has too many vertices"));
            }
        }
        visiting.pop();
        self.cost.insert((part, object), total);
        Ok(total)
    }

    fn place(
        &mut self,
        part: usize,
        object: u32,
        assembly: u32,
        matrix: Mat4,
    ) -> Result<(), ModelError> {
        let parts = self.parts;
        let Some(o) = parts[part].1.objects.get(&object) else {
            self.missing += 1;
            return Ok(());
        };
        // A subtree that draws nothing is not walked, however often it is repeated.
        if self.cost.get(&(part, object)) == Some(&[0, 0]) {
            return Ok(());
        }
        self.visits += 1;
        if self.visits > MAX_VISITS {
            return Err(bad("the model has too many parts"));
        }
        if o.mesh.as_ref().is_some_and(|m| !m.indices.is_empty()) && o.kind != Kind::Hidden {
            if self.out.len() >= MAX_PLACEMENTS {
                return Err(bad("the model has too many parts"));
            }
            self.out.push(Placed {
                part,
                object,
                assembly,
                matrix,
            });
        }
        if o.kind == Kind::Hidden {
            return Ok(());
        }
        let children: Vec<(usize, u32, Mat4)> = o
            .components
            .iter()
            .filter_map(|c| Some((self.part_of(part, &c.path)?, c.object, c.matrix)))
            .collect();
        for (p, id, m) in children {
            self.place(p, id, assembly, multiply(&matrix, &m))?;
        }
        Ok(())
    }

    fn run(mut self, warnings: &mut Vec<Warning>) -> Result<Vec<Placed>, ModelError> {
        let parts = self.parts;
        let root = &parts[0].1;
        let items: Vec<(usize, u32, Mat4)> = root
            .items
            .iter()
            .filter_map(|i| Some((self.part_of(0, &i.path)?, i.object, i.matrix)))
            .collect();
        let mut total = [0usize; 2];
        for &(part, object, matrix) in &items {
            let c = self.cost(part, object, &mut Vec::new())?;
            total = [total[0].saturating_add(c[0]), total[1].saturating_add(c[1])];
            if total[0] > MAX_VERTICES || total[1] > MAX_INDICES {
                return Err(bad("the model has too many vertices"));
            }
            self.place(part, object, object, matrix)?;
        }
        if self.missing > 0 {
            warnings.push(Warning::Skipped {
                what: "build items and components of objects the package does not have".into(),
                count: self.missing,
            });
        }
        Ok(self.out)
    }
}

/// The scene materials and textures the texture groups of the model parts ask for.
struct Materials<'a> {
    package: &'a Package<'a>,
    parts: &'a [(String, Model)],
    made: HashMap<(usize, u32), Option<u32>>,
    materials: Vec<Material>,
    textures: Vec<Texture>,
    by_path: HashMap<String, Option<u32>>,
    warnings: Vec<Warning>,
}

impl<'a> Materials<'a> {
    fn new(package: &'a Package<'a>, parts: &'a [(String, Model)]) -> Self {
        Self {
            package,
            parts,
            made: HashMap::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            by_path: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    /// The scene material that shows `texture2d` resource `id` of a part.
    fn get(&mut self, part: usize, id: u32) -> Option<u32> {
        if let Some(&m) = self.made.get(&(part, id)) {
            return m;
        }
        let made = self.make(part, id);
        self.made.insert((part, id), made);
        made
    }

    fn make(&mut self, part: usize, id: u32) -> Option<u32> {
        let t = self.parts[part].1.tex2d.get(&id)?;
        let wrap = |w: u8| match w {
            1 => Wrap::Clamp,
            2 => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        let texture = match self.by_path.get(&t.path) {
            Some(&cached) => cached,
            None => {
                let made = match self.package.read(&t.path, TEXTURE_LIMIT) {
                    Ok(Some(bytes)) => {
                        self.textures.push(Texture {
                            source: TextureSource::Embedded {
                                bytes: Arc::from(bytes),
                                mime: Some(t.content_type.clone()).filter(|m| !m.is_empty()),
                            },
                            wrap_s: wrap(t.wrap[0]),
                            wrap_t: wrap(t.wrap[1]),
                            role: TextureRole::Color,
                        });
                        Some(self.textures.len() as u32 - 1)
                    }
                    _ => {
                        self.warnings
                            .push(Warning::MissingFile(PathBuf::from(&t.path)));
                        None
                    }
                };
                self.by_path.insert(t.path.clone(), made);
                made
            }
        }?;
        self.materials.push(Material {
            name: format!("texture {id}"),
            base_color_texture: Some(TextureRef {
                texture,
                transform: None,
            }),
            ..Material::default()
        });
        Some(self.materials.len() as u32 - 1)
    }

    fn finish(self, build: &mut MeshBuild) {
        build.materials = self.materials;
        build.textures = self.textures;
        build.warnings.extend(self.warnings);
    }
}
