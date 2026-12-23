//! One FBX mesh as a welded vertex list and triangle list in the mesh's own space, split into one
//! run per material slot. The scene places it (once per node that shows it).

use ufbx::{AllocatorOpts, Mesh, VertexStream};

use super::super::error::ModelError;
use super::super::mesh::MAX_INDICES;
use super::super::place::{Run, Shape};
use super::super::scene::Vertex;

/// What building one mesh gives besides the shape.
pub(super) struct Built {
    pub shape: Shape,
    /// Faces with fewer than three corners, which draw nothing.
    pub degenerate: usize,
}

fn v3(v: ufbx::Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// A colour component as the byte the vertex stores.
fn byte(c: f64) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Triangulates the faces of `mesh` run by run and welds equal corners (same position, normal, uv
/// and colour).
pub(super) fn build(mesh: &Mesh) -> Result<Built, ModelError> {
    let corners = mesh.num_triangles.saturating_mul(3);
    if corners > MAX_INDICES {
        return Err(ModelError::malformed("the model has too many vertices"));
    }
    if !mesh.vertex_position.exists {
        return Ok(Built {
            shape: Shape {
                vertices: Vec::new(),
                indices: Vec::new(),
                runs: Vec::new(),
                normals: false,
                colors: false,
            },
            degenerate: 0,
        });
    }
    let (normals, uvs, colors) = (
        mesh.vertex_normal.exists,
        mesh.vertex_uv.exists,
        mesh.vertex_color.exists,
    );
    let corner = |c: usize| Vertex {
        position: v3(mesh.vertex_position[c]),
        normal: if normals {
            v3(mesh.vertex_normal[c])
        } else {
            [0.0; 3]
        },
        uv: if uvs {
            let t = mesh.vertex_uv[c];
            [t.x as f32, 1.0 - t.y as f32]
        } else {
            [0.0; 2]
        },
        color: if colors {
            let c = mesh.vertex_color[c];
            [byte(c.x), byte(c.y), byte(c.z), byte(c.w)]
        } else {
            [255; 4]
        },
    };

    let mut soup: Vec<Vertex> = Vec::with_capacity(corners);
    let mut runs: Vec<Run> = Vec::new();
    let mut degenerate = 0;
    let mut scratch = vec![0u32; mesh.max_face_triangles.max(1) * 3];
    let mut add_face = |face: ufbx::Face, soup: &mut Vec<Vertex>| {
        let first = face.index_begin as usize;
        match face.num_indices {
            0..=2 => degenerate += 1,
            3 => soup.extend((first..first + 3).map(corner)),
            _ => {
                let n = mesh.triangulate_face(&mut scratch, face) as usize * 3;
                soup.extend(scratch[..n].iter().map(|&c| corner(c as usize)));
            }
        }
    };
    if mesh.material_parts.is_empty() {
        for &face in mesh.faces.iter() {
            add_face(face, &mut soup);
        }
        runs.push(Run {
            slot: 0,
            first: 0,
            count: soup.len() as u32,
        });
    } else {
        for part in mesh.material_parts.iter() {
            let first = soup.len();
            for &f in part.face_indices.iter() {
                add_face(mesh.faces[f as usize], &mut soup);
            }
            if soup.len() > first {
                runs.push(Run {
                    slot: part.index,
                    first: first as u32,
                    count: (soup.len() - first) as u32,
                });
            }
        }
    }

    let mut indices = vec![0u32; soup.len()];
    let unique = if soup.is_empty() {
        0
    } else {
        let mut streams = [VertexStream::new(&mut soup[..])];
        let limit = AllocatorOpts {
            memory_limit: 3 << 30,
            ..AllocatorOpts::default()
        };
        ufbx::generate_indices(&mut streams, &mut indices, limit).map_err(|e| {
            ModelError::malformed(format!("cannot weld the vertices: {}", e.description))
        })?
    };
    soup.truncate(unique);
    soup.shrink_to_fit();
    Ok(Built {
        shape: Shape {
            vertices: soup,
            indices,
            runs,
            normals,
            colors,
        },
        degenerate,
    })
}
