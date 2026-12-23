//! One FBX mesh as a welded vertex list and triangle list in the mesh's own space, split into one
//! run per material slot. The scene places it (once per node that shows it).

use rayon::prelude::*;
use ufbx::Mesh;

use super::super::error::ModelError;
use super::super::mesh::{MAX_INDICES, PARALLEL_MIN_TRIANGLES};
use super::super::normals::weld_keys;
use super::super::place::{Run, Shape};
use super::super::scene::Vertex;

/// What building one mesh gives besides the shape.
pub(super) struct Built {
    pub shape: Shape,
    /// Faces with fewer than three corners, which draw nothing.
    pub degenerate: usize,
    /// True when the positions are in the mesh's own space and the node's matrix still applies;
    /// false for a skinned mesh, whose positions are already in the world.
    pub local: bool,
}

fn v3(v: ufbx::Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// A colour component as the byte the vertex stores.
fn byte(c: f64) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// One attribute of a mesh as plain slices: its values and, per face corner, which value.
struct Attribute<'m, T> {
    values: &'m [T],
    indices: &'m [u32],
}

impl<T: Copy> Attribute<'_, T> {
    fn at(&self, corner: usize) -> T {
        self.values[self.indices[corner] as usize]
    }

    /// Which value a corner uses (0 when the attribute is missing, so the key still has a slot).
    fn key(&self, corner: usize) -> u32 {
        self.indices.get(corner).copied().unwrap_or(0)
    }
}

/// Triangulates the faces of `mesh` run by run and welds corners that use the same position,
/// normal, uv and colour values. The saved pose is built: skinning and blend shapes at their
/// stored weights, as ufbx evaluated them at load.
pub(super) fn build(mesh: &Mesh) -> Result<Built, ModelError> {
    let corners = mesh.num_triangles.saturating_mul(3);
    if corners > MAX_INDICES {
        return Err(ModelError::malformed("the model has too many vertices"));
    }
    let local = mesh.skinned_is_local || !mesh.skinned_position.exists;
    let (position, normal) = if mesh.skinned_position.exists {
        (&mesh.skinned_position, &mesh.skinned_normal)
    } else {
        (&mesh.vertex_position, &mesh.vertex_normal)
    };
    if !position.exists {
        return Ok(Built {
            shape: Shape {
                vertices: Vec::new(),
                indices: Vec::new(),
                runs: Vec::new(),
                normals: false,
                colors: false,
            },
            degenerate: 0,
            local,
        });
    }
    let (has_normals, has_uvs, has_colors) = (
        normal.exists,
        mesh.vertex_uv.exists,
        mesh.vertex_color.exists,
    );
    let pos = Attribute {
        values: &position.values,
        indices: &position.indices,
    };
    let nor = Attribute {
        values: &normal.values,
        indices: &normal.indices,
    };
    let uv = Attribute {
        values: &mesh.vertex_uv.values,
        indices: &mesh.vertex_uv.indices,
    };
    let col = Attribute {
        values: &mesh.vertex_color.values,
        indices: &mesh.vertex_color.indices,
    };

    // The mesh corner behind every triangle corner, run by run.
    let mut order: Vec<u32> = Vec::with_capacity(corners);
    let mut runs: Vec<Run> = Vec::new();
    let mut degenerate = 0;
    let mut scratch = vec![0u32; mesh.max_face_triangles.max(1) * 3];
    let mut add_face = |face: ufbx::Face, order: &mut Vec<u32>| {
        let first = face.index_begin;
        match face.num_indices {
            0..=2 => degenerate += 1,
            3 => order.extend(first..first + 3),
            _ => {
                let n = mesh.triangulate_face(&mut scratch, face) as usize * 3;
                order.extend_from_slice(&scratch[..n]);
            }
        }
    };
    if mesh.material_parts.is_empty() {
        for &face in mesh.faces.iter() {
            add_face(face, &mut order);
        }
        runs.push(Run {
            slot: 0,
            first: 0,
            count: order.len() as u32,
        });
    } else {
        for part in mesh.material_parts.iter() {
            let first = order.len();
            for &f in part.face_indices.iter() {
                add_face(mesh.faces[f as usize], &mut order);
            }
            if order.len() > first {
                runs.push(Run {
                    slot: part.index,
                    first: first as u32,
                    count: (order.len() - first) as u32,
                });
            }
        }
    }

    // Corners with the same attribute values are one vertex, numbered in order of first use.
    let n = order.len();
    let rep = if n == 0 {
        Vec::new()
    } else {
        weld_keys(n, |i| {
            let c = order[i] as usize;
            [
                pos.key(c),
                if has_normals { nor.key(c) } else { 0 },
                if has_uvs { uv.key(c) } else { 0 },
                if has_colors { col.key(c) } else { 0 },
            ]
        })
    };
    let mut indices = vec![0u32; n];
    let mut firsts: Vec<u32> = Vec::new();
    for i in 0..n {
        indices[i] = if rep[i] as usize == i {
            firsts.push(order[i]);
            firsts.len() as u32 - 1
        } else {
            indices[rep[i] as usize]
        };
    }
    drop(rep);
    let corner = |&c: &u32| {
        let c = c as usize;
        Vertex {
            position: v3(pos.at(c)),
            normal: if has_normals { v3(nor.at(c)) } else { [0.0; 3] },
            uv: if has_uvs {
                let t = uv.at(c);
                [t.x as f32, 1.0 - t.y as f32]
            } else {
                [0.0; 2]
            },
            color: if has_colors {
                let c = col.at(c);
                [byte(c.x), byte(c.y), byte(c.z), byte(c.w)]
            } else {
                [255; 4]
            },
        }
    };
    let vertices: Vec<Vertex> = if firsts.len() > PARALLEL_MIN_TRIANGLES {
        firsts.par_iter().map(corner).collect()
    } else {
        firsts.iter().map(corner).collect()
    };
    Ok(Built {
        shape: Shape {
            vertices,
            indices,
            runs,
            normals: has_normals,
            colors: has_colors,
        },
        degenerate,
        local,
    })
}
