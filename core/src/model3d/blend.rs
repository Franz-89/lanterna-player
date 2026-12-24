//! Blender files (`.blend`), read without Blender: the mesh each visible object starts from, with
//! its transform, materials and textures.
//!
//! What Blender computes from that mesh (modifiers, curves, text, metaballs) is not here; the scene
//! says how many objects lack it in a [`Warning::MissingModifiers`], and the apps may convert the
//! file with Blender itself when it is installed.
//!
//! - `file.rs`: unpacking (gzip, zstd), header, block table, pointer lookup. A pointer is looked
//!   up in the table of blocks and never followed outside the file.
//! - `dna.rs`: the structure table of the file; fields are read by name through it.
//! - `world.rs`: the active scene, visible objects, parents and instanced collections.
//! - `mesh.rs`, `attrs.rs`: the mesh in every layout; `shape.rs`: triangles and normals.
//! - `network.rs`: paths that name another machine, in the file and in the libraries it links.
//! - `material.rs`: the Principled node and its image textures.

mod attrs;
mod dna;
mod file;
mod material;
mod mesh;
mod network;
mod shape;
mod world;

#[cfg(test)]
pub(super) mod tests;

use std::collections::HashMap;
use std::path::Path;

use super::error::ModelError;
use super::format::ModelFormat;
use super::mesh::MeshBuild;
use super::place::{Instance, Placement, Shape, assemble};
use super::scene::{Scene, UpAxis, Warning};
use file::{File, Rec};
use material::Materials;

/// The picture a `.blend` carries of itself: the last viewport it was saved from.
pub struct Preview {
    pub width: u32,
    pub height: u32,
    /// RGBA8, rows from the top.
    pub rgba: Vec<u8>,
}

/// Largest preview side taken; Blender writes 256 at most.
const PREVIEW_SIDE: usize = 1024;
/// How much of an unpacked file is read to find its preview.
const PREVIEW_WINDOW: usize = 4 << 20;

/// The embedded preview of the file, if it has one. Only the start of the file is read.
pub fn preview(bytes: &[u8]) -> Option<Preview> {
    let data = file::unpack_up_to(bytes, PREVIEW_WINDOW, true).ok()?;
    let (block, le) = file::first_block(&data, b"TEST").ok()??;
    let int = |at: usize| -> Option<usize> {
        let b: [u8; 4] = block.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(if le {
            i32::from_le_bytes(b)
        } else {
            i32::from_be_bytes(b)
        })
        .ok()
    };
    let (width, height) = (int(0)?, int(4)?);
    if width == 0 || height == 0 || width > PREVIEW_SIDE || height > PREVIEW_SIDE {
        return None;
    }
    let pixels = block.get(8..8 + width * height * 4)?;
    // Blender's rows run from the bottom up.
    let mut rgba = Vec::with_capacity(pixels.len());
    for row in pixels.chunks_exact(width * 4).rev() {
        rgba.extend_from_slice(row);
    }
    Some(Preview {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// The embedded preview of the file at `path`, reading no more of it than the preview needs (it
/// sits at the start of the file).
pub fn preview_file(path: &Path) -> Option<Preview> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(PREVIEW_WINDOW as u64)
        .read_to_end(&mut head)
        .ok()?;
    preview(&head)
}

/// True when the file names a network location (`\\server\share`): a program that opens it would
/// contact that server on Windows. A file that cannot be unpacked to look is not vouched for.
/// Linked libraries are not followed; see [`links_network_path`].
pub fn names_network_paths(bytes: &[u8]) -> bool {
    network::names_network_paths(bytes)
}

/// [`names_network_paths`] for the file at `path` (whose `bytes` are given) and every library it
/// links, resolved beside it, recursively, within limits of files and size.
pub fn links_network_path(path: &Path, bytes: &[u8]) -> bool {
    network::links_network_path(path, bytes)
}

/// The pointer at `index` of the pointer array `array` points to.
fn pointer_at(rec: &Rec, array: &str, index: usize) -> u64 {
    let Some(bytes) = rec.bytes(array) else {
        return 0;
    };
    bytes
        .get(index * rec.file.ptr_size..)
        .map_or(0, |b| rec.file.read_ptr(b))
}

/// Which material each slot of an object uses: the object's own when the slot is linked to the
/// object, else the mesh's.
fn slot_materials(object: &Rec, mesh: &Rec, materials: &mut Materials) -> Vec<Option<u32>> {
    let count = usize::try_from(object.int("totcol").max(mesh.int("totcol")))
        .unwrap_or(0)
        .min(1 << 12);
    let links = object.bytes("matbits").unwrap_or(&[]);
    (0..count)
        .map(|i| {
            let own = links.get(i).is_some_and(|&b| b != 0);
            let address = if own {
                pointer_at(object, "mat", i)
            } else {
                pointer_at(mesh, "mat", i)
            };
            materials.get(address)
        })
        .collect()
}

/// Reads a `.blend` held in memory. `base_dir` is the folder of the file, where images it links to
/// are looked for.
pub(super) fn load(bytes: &[u8], base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    let data = file::unpack(bytes)?;
    let file = File::parse(&data)?;
    let collected = world::collect(&file);
    let mut materials = Materials::new(&file, base_dir);

    // One shape per mesh, however many objects show it.
    let mut shapes: Vec<Shape> = Vec::new();
    let mut shape_of: HashMap<u64, Option<usize>> = HashMap::new();
    let mut failed = 0usize;
    let mut first_error = None;
    let mut instances: Vec<(usize, Placement, Vec<Option<u32>>)> = Vec::new();
    for placed in &collected.placed {
        let address = placed.object.ptr("data");
        let Some(mesh) = placed.object.target_of("data", "Mesh") else {
            continue;
        };
        let index = match shape_of.get(&address) {
            Some(&known) => known,
            None => {
                let made = mesh::read(&file, &mesh).and_then(|m| {
                    // Vertex colours show when a material of the mesh reads them.
                    let colors = (0..mesh.int("totcol").clamp(0, 1 << 12) as usize).any(|i| {
                        materials
                            .get(pointer_at(&mesh, "mat", i))
                            .is_some_and(|id| materials.vertex_colors[id as usize])
                    });
                    shape::build(&m, colors)
                });
                let index = match made {
                    Ok(shape) if !shape.indices.is_empty() => {
                        shapes.push(shape);
                        Some(shapes.len() - 1)
                    }
                    Ok(_) => None,
                    Err(e) => {
                        failed += 1;
                        first_error.get_or_insert(e);
                        None
                    }
                };
                shape_of.insert(address, index);
                index
            }
        };
        if let Some(index) = index {
            instances.push((
                index,
                Placement::new(placed.matrix),
                slot_materials(&placed.object, &mesh, &mut materials),
            ));
        }
    }
    if instances.is_empty() {
        return Err(first_error.unwrap_or(ModelError::Empty));
    }

    let mut build = MeshBuild::new(ModelFormat::Blend, UpAxis::Z);
    let placed: Vec<Instance> = instances
        .into_iter()
        .map(|(index, placement, slots)| Instance {
            shape: &shapes[index],
            placement,
            slots,
        })
        .collect();
    assemble(&placed, &mut build)?;
    build.materials = materials.list;
    build.textures = materials.textures;
    build.warnings = materials.warnings;
    if failed > 0 {
        build.warnings.push(Warning::Skipped {
            what: "meshes that could not be read".into(),
            count: failed,
        });
    }
    if collected.skipped > 0 {
        build.warnings.push(Warning::Skipped {
            what: "objects past the limits of the reader".into(),
            count: collected.skipped,
        });
    }
    if collected.missing.objects > 0 {
        build.warnings.push(Warning::MissingModifiers {
            objects: collected.missing.objects,
            names: collected
                .missing
                .names
                .iter()
                .take(world::MAX_NAMES)
                .cloned()
                .collect(),
        });
    }
    build.finish()
}
