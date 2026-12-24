//! Meshes that a file places several times, each with its own matrix (FBX nodes, 3MF build items
//! and components): the shape is built once in its own space, then copied into the scene's vertex
//! and index buffers once per placement.

use rayon::prelude::*;

use super::error::ModelError;
use super::math::{IDENTITY, Mat4};
use super::mesh::{MAX_INDICES, MAX_VERTICES, MeshBuild, PARALLEL_MIN_TRIANGLES};
use super::scene::{Part, Vertex};

/// A transform for positions and normals. A mirroring transform reverses the winding of every
/// triangle, which the loader reads from [`flip`](Self::flip).
pub(crate) struct Placement {
    m: Mat4,
    /// Columns of the cofactor matrix of the upper 3x3, signed by the determinant: the normal
    /// matrix up to a positive scale.
    normal: [[f32; 3]; 3],
    identity: bool,
    pub flip: bool,
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl Placement {
    pub fn new(m: Mat4) -> Self {
        let c0 = [m[0], m[1], m[2]];
        let c1 = [m[4], m[5], m[6]];
        let c2 = [m[8], m[9], m[10]];
        let n0 = cross(c1, c2);
        let det = c0[0] * n0[0] + c0[1] * n0[1] + c0[2] * n0[2];
        let sign = if det < 0.0 { -1.0 } else { 1.0 };
        let scaled = |v: [f32; 3]| v.map(|x| x * sign);
        Self {
            m,
            normal: [scaled(n0), scaled(cross(c2, c0)), scaled(cross(c0, c1))],
            identity: m == IDENTITY,
            flip: det < 0.0,
        }
    }

    #[inline]
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        if self.identity {
            return p;
        }
        let m = &self.m;
        [
            m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
            m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
            m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        ]
    }

    /// The transformed normal, unit length (a zero or non-finite vector becomes zero).
    #[inline]
    pub fn normal(&self, n: [f32; 3]) -> [f32; 3] {
        let c = &self.normal;
        let v = if self.identity {
            n
        } else {
            [
                c[0][0] * n[0] + c[1][0] * n[1] + c[2][0] * n[2],
                c[0][1] * n[0] + c[1][1] * n[1] + c[2][1] * n[2],
                c[0][2] * n[0] + c[1][2] * n[1] + c[2][2] * n[2],
            ]
        };
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if len > 0.0 && len.is_finite() {
            [v[0] / len, v[1] / len, v[2] / len]
        } else {
            [0.0; 3]
        }
    }
}

/// The triangles of one material slot of a [`Shape`]: a range of its indices.
#[derive(Clone, Copy)]
pub(crate) struct Run {
    /// Which of the instance's materials the triangles use.
    pub slot: u32,
    pub first: u32,
    pub count: u32,
}

/// A mesh in its own space: welded vertices and a triangle list split into runs by material.
pub(crate) struct Shape {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub runs: Vec<Run>,
    /// The vertices carry normals from the file.
    pub normals: bool,
    /// The vertices carry colours from the file.
    pub colors: bool,
}

/// One placement of a shape, with the scene material of each of its slots.
pub(crate) struct Instance<'a> {
    pub shape: &'a Shape,
    pub placement: Placement,
    pub slots: Vec<Option<u32>>,
}

/// Copies every instance into the build's vertex and index buffers (on all cores when the scene is
/// big), makes one part per run of one material, and sets `has_normals` and `vertex_colors`. The
/// sizes are checked against the scene limits before anything is allocated.
pub(crate) fn assemble(instances: &[Instance], build: &mut MeshBuild) -> Result<(), ModelError> {
    let (mut vtotal, mut itotal) = (0usize, 0usize);
    for i in instances {
        vtotal = vtotal.saturating_add(i.shape.vertices.len());
        itotal = itotal.saturating_add(i.shape.indices.len());
        if vtotal > MAX_VERTICES || itotal > MAX_INDICES {
            return Err(ModelError::malformed("the model has too many vertices"));
        }
    }
    if itotal == 0 {
        return Err(ModelError::Empty);
    }
    let mut vertices = vec![Vertex::default(); vtotal];
    let mut indices = vec![0u32; itotal];
    type Job<'a> = (&'a Instance<'a>, u32, &'a mut [Vertex], &'a mut [u32]);
    let mut work: Vec<Job> = Vec::with_capacity(instances.len());
    let (mut v_rest, mut i_rest) = (&mut vertices[..], &mut indices[..]);
    let mut base = 0u32;
    for i in instances {
        let (v, vr) = v_rest.split_at_mut(i.shape.vertices.len());
        let (x, xr) = i_rest.split_at_mut(i.shape.indices.len());
        (v_rest, i_rest) = (vr, xr);
        work.push((i, base, v, x));
        base += i.shape.vertices.len() as u32;
    }
    if itotal / 3 > PARALLEL_MIN_TRIANGLES && work.len() > 1 {
        work.into_par_iter()
            .for_each(|(i, b, v, x)| place(i, b, v, x));
    } else {
        work.into_iter().for_each(|(i, b, v, x)| place(i, b, v, x));
    }

    let mut first_index = 0u32;
    for i in instances {
        for run in &i.shape.runs {
            let material = i.slots.get(run.slot as usize).copied().flatten();
            match build.parts.last_mut() {
                Some(last) if last.material == material => last.index_count += run.count,
                _ => build.parts.push(Part {
                    first_index: first_index + run.first,
                    index_count: run.count,
                    material,
                }),
            }
        }
        first_index += i.shape.indices.len() as u32;
    }
    build.has_normals = instances.iter().all(|i| i.shape.normals);
    build.vertex_colors = instances.iter().any(|i| i.shape.colors);
    build.vertices = vertices;
    build.indices = indices;
    Ok(())
}

/// One instance: positions and normals moved, indices offset (and reversed when the placement
/// mirrors).
fn place(i: &Instance, base: u32, v: &mut [Vertex], x: &mut [u32]) {
    let (shape, placement) = (i.shape, &i.placement);
    let one = |(out, src): (&mut Vertex, &Vertex)| {
        *out = *src;
        out.position = placement.point(src.position);
        if shape.normals {
            out.normal = placement.normal(src.normal);
        }
    };
    if v.len() > PARALLEL_MIN_TRIANGLES {
        v.par_iter_mut()
            .zip(shape.vertices.par_iter())
            .for_each(one);
    } else {
        v.iter_mut().zip(shape.vertices.iter()).for_each(one);
    }
    for (o, &s) in x.iter_mut().zip(&shape.indices) {
        *o = base + s;
    }
    if placement.flip {
        x.as_chunks_mut::<3>()
            .0
            .iter_mut()
            .for_each(|t| t.swap(1, 2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirror_flips_the_winding_and_keeps_normals_outward() {
        let mut m = IDENTITY;
        m[0] = -1.0;
        let p = Placement::new(m);
        assert!(p.flip);
        assert_eq!(p.point([1.0, 2.0, 3.0]), [-1.0, 2.0, 3.0]);
        assert_eq!(p.normal([1.0, 0.0, 0.0]), [-1.0, 0.0, 0.0]);
        assert!(!Placement::new(IDENTITY).flip);
    }

    #[test]
    fn a_stretch_bends_normals_the_inverse_way() {
        let mut m = IDENTITY;
        m[0] = 4.0;
        let n = Placement::new(m).normal([1.0, 1.0, 0.0]);
        assert!(n[0] < n[1], "{n:?}");
        assert!(Placement::new(m).normal([f32::NAN, 0.0, 0.0]) == [0.0; 3]);
    }
}
