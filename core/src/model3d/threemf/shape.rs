//! One 3MF mesh object as a [`Shape`]: positions, and the colours and texture coordinates its
//! triangles name through their property indices. A mesh with no properties keeps its shared
//! vertices; a mesh with properties gets one vertex per triangle corner (the scene welds equal
//! ones again) and its triangles are grouped by texture.

use super::super::error::ModelError;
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
    let mut textures: Vec<u32> = Vec::new();
    let mut slot_of = vec![0u32; triangles];
    let mut corners = vec![Vertex::default(); triangles * 3];
    let mut colors = fallback.is_some();
    for t in 0..triangles {
        let prop = mesh.props.get(t).copied().unwrap_or(Prop {
            pid: NONE,
            p: [NONE; 3],
        });
        let pid = if prop.pid != NONE {
            prop.pid
        } else {
            object.pid
        };
        let own = prop.p[0] != NONE;
        let at = |k: usize| if own { prop.p[k] } else { object.pindex };
        for k in 0..3 {
            let v = &mut corners[t * 3 + k];
            v.position = mesh.vertices[mesh.indices[t * 3 + k] as usize];
            v.color = tint;
            // A base material belongs to the whole triangle: its first index counts.
            let index = if is_base(model, pid) { at(0) } else { at(k) };
            match look(model, pid, index, 0) {
                Look::Color(c) => {
                    v.color = c;
                    colors = true;
                }
                Look::Texture { texture, uv } => {
                    v.uv = [uv[0], 1.0 - uv[1]];
                    let slot = match textures.iter().position(|&x| x == texture) {
                        Some(i) => i + 1,
                        None => {
                            textures.push(texture);
                            textures.len()
                        }
                    };
                    slot_of[t] = slot as u32;
                }
                Look::Nothing => {}
            }
        }
    }

    // Triangles of one texture together, in file order inside each group.
    let mut order: Vec<u32> = (0..triangles as u32).collect();
    if !textures.is_empty() {
        order.sort_by_key(|&t| slot_of[t as usize]);
    }
    let mut vertices = Vec::with_capacity(triangles * 3);
    let mut runs: Vec<Run> = Vec::new();
    for &t in &order {
        let slot = slot_of[t as usize];
        vertices.extend_from_slice(&corners[t as usize * 3..t as usize * 3 + 3]);
        match runs.last_mut() {
            Some(r) if r.slot == slot => r.count += 3,
            _ => runs.push(Run {
                slot,
                first: vertices.len() as u32 - 3,
                count: 3,
            }),
        }
    }
    Ok(Built {
        shape: Shape {
            indices: (0..vertices.len() as u32).collect(),
            vertices,
            runs,
            normals: false,
            colors,
        },
        textures,
    })
}
