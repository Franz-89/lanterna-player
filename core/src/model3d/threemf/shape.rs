//! One 3MF mesh object as a [`Shape`]: positions, and the colours and texture coordinates its
//! triangles name through their property indices. A mesh with no properties keeps its shared
//! vertices; a mesh with properties gets one vertex per distinct (vertex, property) pair, welded
//! here, and its triangles are grouped by texture.

use super::super::error::ModelError;
use rayon::prelude::*;

use super::super::mesh::PARALLEL_MIN_TRIANGLES;
use super::super::normals::weld_keys;
use super::super::place::{Run, Shape};
use super::super::scene::Vertex;
use super::model::{Model, NONE, Object, Prop};

/// A shape and the texture each of its slots 1.. uses (slot 0 has none).
pub(super) struct Built {
    pub shape: Shape,
    /// `texture2d` resource ids, slot `k + 1` uses `textures[k]`.
    pub textures: Vec<u32>,
}

enum Look {
    Color([u8; 4]),
    Texture { texture: u32, uv: [f32; 2] },
    Nothing,
}

/// What property `index` of group `pid` stands for. Composites and multi-property groups stand
/// for their first layer, one step deep.
fn look(model: &Model, pid: u32, index: u32, depth: u8) -> Look {
    let at = index as usize;
    if let Some(c) = model.base.get(&pid).or_else(|| model.colors.get(&pid)) {
        return c.get(at).map_or(Look::Nothing, |&c| Look::Color(c));
    }
    if let Some(g) = model.tex_groups.get(&pid) {
        return g.coords.get(at).map_or(Look::Nothing, |&uv| Look::Texture {
            texture: g.texture,
            uv,
        });
    }
    if depth == 0 {
        if let Some(&(matid, first)) = model.composites.get(&pid) {
            return look(model, matid, first, 1);
        }
        if let Some(&(group, first)) = model.multi.get(&pid).and_then(|m| m.get(at)) {
            return look(model, group, first, 1);
        }
    }
    Look::Nothing
}

fn is_base(model: &Model, pid: u32) -> bool {
    model.base.contains_key(&pid)
}

pub(super) fn build(
    model: &Model,
    object: &Object,
    fallback: Option<[u8; 4]>,
) -> Result<Built, ModelError> {
    let empty = || Built {
        shape: Shape {
            vertices: Vec::new(),
            indices: Vec::new(),
            runs: Vec::new(),
            normals: false,
            colors: false,
        },
        textures: Vec::new(),
    };
    let Some(mesh) = &object.mesh else {
        return Ok(empty());
    };
    let n = mesh.vertices.len();
    if mesh.indices.iter().any(|&i| i as usize >= n) {
        return Err(ModelError::malformed(
            "an index points past the last vertex",
        ));
    }
    let tint = fallback.unwrap_or([255; 4]);
    let plain = mesh.props.is_empty() && object.pid == NONE;
    if plain {
        let vertices = mesh
            .vertices
            .iter()
            .map(|&position| Vertex {
                position,
                color: tint,
                ..Vertex::default()
            })
            .collect();
        return Ok(Built {
            shape: Shape {
                vertices,
                indices: mesh.indices.clone(),
                runs: vec![Run {
                    slot: 0,
                    first: 0,
                    count: mesh.indices.len() as u32,
                }],
                normals: false,
                colors: fallback.is_some(),
            },
            textures: Vec::new(),
        });
    }

    let triangles = mesh.indices.len() / 3;
    let none = Prop {
        pid: NONE,
        p: [NONE; 3],
    };
    // Per triangle: the property group, the property index of each corner (a base material
    // belongs to the whole triangle, so its first index counts for all three) and, when the group
    // is a texture, the slot of that texture.
    let textured =
        !model.tex_groups.is_empty() || !model.composites.is_empty() || !model.multi.is_empty();
    let mut textures: Vec<u32> = Vec::new();
    let mut slot_of = vec![0u32; if textured { triangles } else { 0 }];
    let look_of = |t: usize| -> (u32, [u32; 3]) {
        let prop = mesh.props.get(t).copied().unwrap_or(none);
        let pid = if prop.pid != NONE {
            prop.pid
        } else {
            object.pid
        };
        let own = prop.p[0] != NONE;
        let at = |k: usize| if own { prop.p[k] } else { object.pindex };
        let all = is_base(model, pid);
        (
            pid,
            std::array::from_fn(|k| if all { at(0) } else { at(k) }),
        )
    };
    let looks: Vec<(u32, [u32; 3])> = if triangles > PARALLEL_MIN_TRIANGLES {
        (0..triangles).into_par_iter().map(look_of).collect()
    } else {
        (0..triangles).map(look_of).collect()
    };
    let corner_look = |t: usize| looks[t];
    if textured {
        for (t, slot) in slot_of.iter_mut().enumerate() {
            let (pid, idx) = corner_look(t);
            if let Look::Texture { texture, .. } = look(model, pid, idx[0], 0) {
                *slot = match textures.iter().position(|&x| x == texture) {
                    Some(i) => i as u32 + 1,
                    None => {
                        textures.push(texture);
                        textures.len() as u32
                    }
                };
            }
        }
    }

    // Triangles of one texture together, in file order inside each group.
    let mut order: Vec<u32> = (0..triangles as u32).collect();
    if !textures.is_empty() {
        order.sort_by_key(|&t| slot_of[t as usize]);
    }
    let slot = |t: u32| slot_of.get(t as usize).copied().unwrap_or(0);
    let mut runs: Vec<Run> = Vec::new();
    for (j, &t) in order.iter().enumerate() {
        match runs.last_mut() {
            Some(r) if r.slot == slot(t) => r.count += 3,
            _ => runs.push(Run {
                slot: slot(t),
                first: j as u32 * 3,
                count: 3,
            }),
        }
    }

    // Corners with the same vertex and the same property are one vertex.
    let corners = order.len() * 3;
    let key = |c: usize| {
        let t = order[c / 3] as usize;
        let (pid, idx) = corner_look(t);
        [mesh.indices[t * 3 + c % 3], pid, idx[c % 3]]
    };
    let rep = weld_keys(corners, key);
    let mut indices = vec![0u32; corners];
    let mut firsts: Vec<u32> = Vec::new();
    for c in 0..corners {
        indices[c] = if rep[c] as usize == c {
            firsts.push(c as u32);
            firsts.len() as u32 - 1
        } else {
            indices[rep[c] as usize]
        };
    }
    drop(rep);
    let coloured = std::sync::atomic::AtomicBool::new(false);
    let make = |&c: &u32| {
        let c = c as usize;
        let t = order[c / 3] as usize;
        let (pid, idx) = corner_look(t);
        let mut v = Vertex {
            position: mesh.vertices[mesh.indices[t * 3 + c % 3] as usize],
            color: tint,
            ..Vertex::default()
        };
        match look(model, pid, idx[c % 3], 0) {
            Look::Color(c) => {
                v.color = c;
                coloured.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Look::Texture { uv, .. } => v.uv = [uv[0], 1.0 - uv[1]],
            Look::Nothing => {}
        }
        v
    };
    let vertices: Vec<Vertex> = if firsts.len() > PARALLEL_MIN_TRIANGLES {
        firsts.par_iter().map(make).collect()
    } else {
        firsts.iter().map(make).collect()
    };
    let colors = fallback.is_some() || coloured.load(std::sync::atomic::Ordering::Relaxed);
    Ok(Built {
        shape: Shape {
            vertices,
            indices,
            runs,
            normals: false,
            colors,
        },
        textures,
    })
}
