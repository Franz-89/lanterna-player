//! Autodesk FBX (`.fbx`, binary from version 3000 and ASCII), read by the C library ufbx.
//!
//! - ufbx is told the format (it also reads OBJ, which must never happen here), never opens a file
//!   (textures go through `resource.rs` only) and works under memory and allocation limits.
//! - The scene is read as saved, with no animation: node transforms, geometry transforms and
//!   mirroring apply, hidden nodes are left out, and skinned meshes keep their stored shape.
//!   ufbx converts the axes to right-handed with Y up, so a Z-up file stands upright.
//! - Faces are triangulated by ufbx and corners welded per mesh (`mesh.rs`); a mesh shown by
//!   several nodes is built once and placed several times. Materials are in `material.rs`.
//! - Normals come from the file only when every mesh has them, else they are generated for all.

mod material;
mod mesh;

#[cfg(test)]
pub(super) mod tests;

use std::path::Path;

use rayon::prelude::*;
use ufbx::{Allocator, AllocatorOpts, CoordinateAxes, FileFormat, LoadOpts, MirrorAxis, Node};

use super::error::ModelError;
use super::format::ModelFormat;
use super::math::{IDENTITY, Mat4};
use super::mesh::{MAX_INDICES, MeshBuild, PARALLEL_MIN_TRIANGLES};
use super::place::{Instance, Placement, assemble};
use super::scene::{Scene, UpAxis, Warning};
use material::Converter;
use mesh::Built;

/// Most placements of meshes: every one is copied into the output on its own.
const MAX_PLACEMENTS: usize = 1 << 18;
/// What ufbx may allocate for its work and for the scene it returns, and how many allocations.
const MEMORY_LIMIT: usize = 3 << 30;
const ALLOCATION_LIMIT: usize = 1 << 24;
const NODE_DEPTH_LIMIT: u32 = 1024;

fn bad(message: impl Into<String>) -> ModelError {
    ModelError::malformed(message)
}

fn allocator() -> AllocatorOpts {
    AllocatorOpts {
        allocator: Allocator::Global,
        memory_limit: MEMORY_LIMIT,
        allocation_limit: ALLOCATION_LIMIT,
        ..AllocatorOpts::default()
    }
}

fn options() -> LoadOpts<'static> {
    LoadOpts {
        temp_allocator: allocator(),
        result_allocator: allocator(),
        // The format is FBX or the file is refused: no sniffing, so no OBJ path inside ufbx.
        file_format: FileFormat::Fbx,
        no_format_from_content: true,
        no_format_from_extension: true,
        load_external_files: false,
        ignore_animation: true,
        evaluate_skinning: true,
        ignore_embedded: false,
        node_depth_limit: NODE_DEPTH_LIMIT,
        target_axes: CoordinateAxes::right_handed_y_up(),
        handedness_conversion_axis: MirrorAxis::X,
        handedness_conversion_retain_winding: true,
        use_blender_pbr_material: true,
        ..LoadOpts::default()
    }
}

/// The scene is immutable once loaded, so several threads may read it.
struct Shared<'a>(&'a ufbx::Scene);

#[allow(unsafe_code)]
// SAFETY: `ufbx::Scene` holds raw pointers into memory ufbx owns for as long as the `SceneRoot`
// lives, and nothing writes to it after loading.
unsafe impl Sync for Shared<'_> {}

impl Shared<'_> {
    fn scene(&self) -> &ufbx::Scene {
        self.0
    }
}

pub(super) fn load(bytes: &[u8], base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    let root = ufbx::load_memory(bytes, options()).map_err(|e| match e.type_ {
        ufbx::ErrorType::UnsupportedVersion => {
            ModelError::Unsupported(format!("FBX version ({})", e.description))
        }
        _ => bad(format!("the FBX file is invalid: {}", e.description)),
    })?;
    let scene = Shared(&root);
    let mut placed = placements(scene.scene(), true)?;
    if placed.is_empty() {
        // Some old exporters mark every node hidden; a model that is hidden as a whole is shown.
        placed = placements(scene.scene(), false)?;
    }
    if placed.is_empty() {
        return Err(ModelError::Empty);
    }

    // Every mesh that is shown is built once; its placements share the result.
    let mut wanted: Vec<usize> = placed.iter().map(|p| p.mesh).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let triangles: usize = wanted
        .iter()
        .map(|&i| scene.scene().meshes[i].num_triangles)
        .sum();
    let build_one = |&i: &usize| mesh::build(&scene.scene().meshes[i]).map(|m| (i, m));
    let built: Vec<(usize, Built)> = if triangles > PARALLEL_MIN_TRIANGLES && wanted.len() > 1 {
        wanted.par_iter().map(build_one).collect::<Result<_, _>>()?
    } else {
        wanted.iter().map(build_one).collect::<Result<_, _>>()?
    };
    let mut meshes: Vec<Option<Built>> = (0..scene.scene().meshes.len()).map(|_| None).collect();
    for (i, data) in built {
        meshes[i] = Some(data);
    }
    drop(wanted);

    let mut build = MeshBuild::new(ModelFormat::Fbx, UpAxis::Y);
    let mut converter = Converter::new(base_dir);
    let instances: Vec<Instance> = placed
        .iter()
        .map(|p| {
            let built = meshes[p.mesh].as_ref().expect("every placed mesh is built");
            // The node's own material list wins over the mesh's.
            let list: &[ufbx::Ref<ufbx::Material>] =
                match (&p.node.mesh, p.node.materials.is_empty()) {
                    (Some(mesh), true) => &mesh.materials,
                    _ => &p.node.materials,
                };
            Instance {
                shape: &built.shape,
                placement: Placement::new(if built.local {
                    matrix(&p.node.geometry_to_world)
                } else {
                    IDENTITY
                }),
                slots: list
                    .iter()
                    .enumerate()
                    .map(|(slot, m)| {
                        let used = built.shape.runs.iter().any(|r| r.slot as usize == slot);
                        used.then(|| converter.material(m))
                    })
                    .collect(),
            }
        })
        .collect();
    assemble(&instances, &mut build)?;
    let skipped: usize = placed
        .iter()
        .map(|p| meshes[p.mesh].as_ref().map_or(0, |b| b.degenerate))
        .sum();
    if skipped > 0 {
        build.warnings.push(Warning::Skipped {
            what: "faces with fewer than three corners".into(),
            count: skipped,
        });
    }
    converter.finish();
    build.materials = converter.materials;
    build.textures = converter.textures;
    build.warnings.append(&mut converter.warnings);
    // The scene and the welded meshes are copied into the build; normals need the memory.
    drop(instances);
    drop(meshes);
    drop(root);
    build.finish()
}

/// One node that shows a mesh.
struct Placed<'s> {
    node: &'s Node,
    mesh: usize,
}

/// Matrix of a ufbx transform as the column-major `f32` matrix the scene uses.
fn matrix(m: &ufbx::Matrix) -> Mat4 {
    let f = |v: f64| v as f32;
    [
        f(m.m00),
        f(m.m10),
        f(m.m20),
        0.0,
        f(m.m01),
        f(m.m11),
        f(m.m21),
        0.0,
        f(m.m02),
        f(m.m12),
        f(m.m22),
        0.0,
        f(m.m03),
        f(m.m13),
        f(m.m23),
        1.0,
    ]
}

/// The nodes that show a mesh and are not hidden (a node is hidden when it or an ancestor is).
fn placements(scene: &ufbx::Scene, skip_hidden: bool) -> Result<Vec<Placed<'_>>, ModelError> {
    // 0 unknown, 1 shown, 2 hidden, by the `typed_id` of the node.
    let mut state = vec![0u8; scene.nodes.len()];
    let mut out = Vec::new();
    let mut indices = 0usize;
    for node in &scene.nodes {
        let Some(mesh) = node.mesh.as_ref() else {
            continue;
        };
        if skip_hidden && !shown(node, &mut state) {
            continue;
        }
        indices = indices.saturating_add(mesh.num_triangles.saturating_mul(3));
        if indices > MAX_INDICES || out.len() >= MAX_PLACEMENTS {
            return Err(bad("the model has too many vertices"));
        }
        out.push(Placed {
            node,
            mesh: mesh.element.typed_id as usize,
        });
    }
    Ok(out)
}

fn shown(node: &Node, state: &mut [u8]) -> bool {
    let mut chain: Vec<&Node> = Vec::new();
    let mut at = Some(node);
    let mut known = 1u8;
    while let Some(n) = at {
        match state.get(n.element.typed_id as usize).copied() {
            Some(0) | None => {}
            Some(s) => {
                known = s;
                break;
            }
        }
        chain.push(n);
        at = n.parent.as_deref();
    }
    // From the top down: a hidden node hides everything below it.
    for n in chain.iter().rev() {
        if !n.visible {
            known = 2;
        }
        if let Some(s) = state.get_mut(n.element.typed_id as usize) {
            *s = known;
        }
    }
    known == 1
}
