//! What the loaders of "triangles plus per-vertex data" share: the scene builder and the choice
//! between serial and parallel work.

use rayon::prelude::*;

use super::error::ModelError;
use super::format::ModelFormat;
use super::normals;
use super::points::PointsBuild;
use super::scene::{Bounds, Material, Part, Scene, Texture, UpAxis, Vertex, Warning};

/// Meshes with more triangles than this are processed on all cores; below it the thread hand-off
/// costs more than it saves.
pub(crate) const PARALLEL_MIN_TRIANGLES: usize = 32_768;

/// A scene (every placement of every mesh counted) bigger than this many vertices or indices is
/// refused before anything is allocated; the index buffer is 32 bit.
pub(crate) const MAX_VERTICES: usize = 1 << 24;
pub(crate) const MAX_INDICES: usize = 1 << 25;

/// `(0..n).map(f).collect()`, on all cores when `parallel`. The order of the result is the order of
/// `0..n` either way.
pub(crate) fn par_map<T, F>(n: usize, parallel: bool, f: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync + Send,
{
    if parallel {
        (0..n).into_par_iter().map(f).collect()
    } else {
        (0..n).map(f).collect()
    }
}

/// Runs `f` for every index of `0..n`, on all cores when `parallel`.
pub(crate) fn for_each_index<F>(n: usize, parallel: bool, f: F)
where
    F: Fn(usize) + Sync + Send,
{
    if parallel {
        (0..n).into_par_iter().for_each(f);
    } else {
        (0..n).for_each(f);
    }
}

/// Running sums in place: `data[i]` becomes the sum of `data[..=i]`.
pub(crate) fn inclusive_scan(data: &mut [u32], parallel: bool) {
    const CHUNK: usize = 1 << 16;
    let scan = |chunk: &mut [u32]| {
        let mut sum = 0u32;
        for x in chunk.iter_mut() {
            sum = sum.wrapping_add(*x);
            *x = sum;
        }
        sum
    };
    if !parallel || data.len() <= CHUNK {
        scan(data);
        return;
    }
    let totals: Vec<u32> = data.par_chunks_mut(CHUNK).map(scan).collect();
    let mut offset = 0u32;
    let offsets: Vec<u32> = totals
        .iter()
        .map(|&t| {
            let o = offset;
            offset = offset.wrapping_add(t);
            o
        })
        .collect();
    data.par_chunks_mut(CHUNK)
        .zip(offsets)
        .for_each(|(chunk, o)| chunk.iter_mut().for_each(|x| *x = x.wrapping_add(o)));
}

/// A scene under construction. A loader fills the vertex and index buffers and calls [`finish`](Self::finish),
/// which checks them, generates missing normals, computes the bounds and the default part.
pub(crate) struct MeshBuild {
    pub format: ModelFormat,
    pub up: UpAxis,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Empty: one part with the default material covers the whole index buffer. Generating normals
    /// keeps the order and the number of indices, so parts stay valid.
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub warnings: Vec<Warning>,
    /// The vertices carry normals from the file; when false they are generated.
    pub has_normals: bool,
    /// No two vertices share a position (the loader welded them), so generating normals can skip
    /// the weld.
    pub unique_positions: bool,
    /// The file has colours per vertex.
    pub vertex_colors: bool,
    /// The points of the file (a scan has nothing else).
    pub points: PointsBuild,
}

impl MeshBuild {
    pub fn new(format: ModelFormat, up: UpAxis) -> Self {
        Self {
            format,
            up,
            vertices: Vec::new(),
            indices: Vec::new(),
            parts: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            warnings: Vec::new(),
            has_normals: false,
            unique_positions: false,
            vertex_colors: false,
            points: PointsBuild::default(),
        }
    }

    pub fn finish(mut self) -> Result<Scene, ModelError> {
        self.indices.truncate(self.indices.len() / 3 * 3);
        let has_triangles = !self.vertices.is_empty() && !self.indices.is_empty();
        if !has_triangles && self.points.is_empty() {
            return Err(ModelError::Empty);
        }
        if !has_triangles {
            self.vertices = Vec::new();
            self.indices = Vec::new();
            self.parts = Vec::new();
            return self.into_scene(Bounds::default(), false);
        }
        let n = self.vertices.len();
        if self.indices.par_iter().any(|&i| i as usize >= n) {
            return Err(ModelError::Malformed(
                "an index points past the last vertex".into(),
            ));
        }
        if !self.has_normals {
            let generate = if self.unique_positions {
                normals::generate_unique
            } else {
                normals::generate
            };
            generate(
                &mut self.vertices,
                &mut self.indices,
                normals::DEFAULT_CREASE_DEG,
            );
        }
        if self.parts.is_empty() {
            self.parts.push(Part {
                first_index: 0,
                index_count: self.indices.len() as u32,
                material: None,
            });
        }
        let bounds = Bounds::from_vertices(&self.vertices);
        self.into_scene(bounds, true)
    }

    fn into_scene(mut self, bounds: Bounds, has_triangles: bool) -> Result<Scene, ModelError> {
        let points = std::mem::take(&mut self.points);
        let mut scene = Scene {
            format: self.format,
            vertices: self.vertices,
            indices: self.indices,
            parts: self.parts,
            materials: self.materials,
            textures: self.textures,
            bounds,
            up: self.up,
            warnings: self.warnings,
            vertex_colors: self.vertex_colors,
            points: Vec::new(),
            cloud: Default::default(),
        };
        points.attach(&mut scene, has_triangles)?;
        Ok(scene)
    }
}
