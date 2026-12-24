//! glTF 2.0 (`.gltf` and `.glb`).
//!
//! The `gltf` crate only parses the JSON (no `import` feature): buffers come from the `.glb` BIN
//! chunk (borrowed, never copied), `data:` URIs or files next to the model, and accessors are read
//! straight into the interleaved vertex buffer, one rayon job per primitive. Every placement of a
//! mesh in the default scene becomes its own copy of the primitives, with the node transform applied.
//!
//! - Triangles, strips and fans are meshes; primitives in POINTS mode are the points of the scene (their
//!   indices are ignored, every position is a point); lines are skipped with a warning.
//! - Normals come from the file only when every primitive has them; otherwise they are generated for
//!   the whole scene, so smoothing is consistent.
//! - UV set 0 and `COLOR_0` are read; images are handed over undecoded.
//! - Compressed files are expanded before the accessors are read: Draco primitives (`draco.rs`) and
//!   meshopt buffer views (`meshopt.rs`) end up as the same accessors a plain file has.

mod accessor;
mod draco;
mod material;
mod meshopt;
mod node;
mod uri;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::gltf::json::accessor::ComponentType;
use ::gltf::json::mesh::{Mode, Semantic};
use ::gltf::json::validation::Checked;
use ::gltf::json::{self, Index};
use rayon::prelude::*;

use super::Point;
use super::color::{alpha_u8, linear_to_srgb_u8};
use super::error::ModelError;
use super::format::ModelFormat;
use super::mesh::{MeshBuild, PARALLEL_MIN_TRIANGLES};
use super::place::Placement;
use super::points::{MAX_POINTS, PointsBuild};
use super::resource::{self, BUFFER_LIMIT};
use super::scene::{Part, Scene, UpAxis, Vertex, Warning};
use accessor::{Acc, Ctx, bad, fill, fill_indices, read_indices};
use uri::Uri;

/// Extensions the loader understands; any other one in `extensionsUsed` is ignored with a warning,
/// in `extensionsRequired` it is an error.
const SUPPORTED_EXTENSIONS: [&str; 8] = [
    "KHR_mesh_quantization",
    "KHR_draco_mesh_compression",
    "EXT_meshopt_compression",
    "KHR_meshopt_compression",
    "EXT_texture_webp",
    "KHR_texture_basisu",
    "KHR_texture_transform",
    "KHR_materials_unlit",
];

/// A scene (every placement of every mesh counted) bigger than this many vertices or indices is
/// refused, before anything is allocated. The index buffer is 32 bit.
const MAX_VERTICES: usize = 1 << 24;
const MAX_INDICES: usize = 1 << 25;
/// An accessor with no buffer view holds only zeros and its sparse values; its count is not backed
/// by file bytes, so it is limited on its own.
const MAX_UNBACKED_COUNT: usize = 1 << 20;

pub(super) fn load(bytes: &[u8], base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    let is_glb = bytes.starts_with(b"glTF");
    let (json_bytes, bin): Chunks = if is_glb {
        split_glb(bytes)?
    } else {
        (Cow::Borrowed(bytes), None)
    };
    let root = json::Root::from_slice(&json_bytes)
        .map_err(|e| bad(format!("the glTF JSON is invalid: {e}")))?;
    if !root.asset.version.starts_with('2') {
        return Err(ModelError::Unsupported(format!(
            "glTF version {}",
            root.asset.version
        )));
    }
    let format = if is_glb {
        ModelFormat::Glb
    } else {
        ModelFormat::Gltf
    };
    let mut build = MeshBuild::new(format, UpAxis::Y);
    check_extensions(&root, &mut build.warnings)?;

    let mut ctx = Ctx::new(&root, load_buffers(&root, bin, base_dir, BUFFERS_TOTAL)?);
    ctx.decoded.views = meshopt::expand(&root, &ctx.buffers)?;
    geometry(&mut ctx, &mut build)?;
    material::convert(&ctx, base_dir, &mut build);
    // The buffers are copied into the scene; generating normals needs the memory.
    drop(ctx);
    build.finish()
}

/// The JSON and the optional BIN chunk of a `.glb`, both borrowed from the file.
/// The JSON and BIN chunks of a `.glb`.
type Chunks<'a> = (Cow<'a, [u8]>, Option<Cow<'a, [u8]>>);

fn split_glb(bytes: &[u8]) -> Result<Chunks<'_>, ModelError> {
    // The container parser subtracts the header size from this field.
    let declared = bytes
        .get(8..12)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if declared.is_none_or(|n| n < 12) {
        return Err(bad("the .glb header is truncated"));
    }
    let glb = ::gltf::binary::Glb::from_slice(bytes)
        .map_err(|e| bad(format!("the .glb container is invalid: {e}")))?;
    Ok((glb.json, glb.bin))
}

fn check_extensions(root: &json::Root, warnings: &mut Vec<Warning>) -> Result<(), ModelError> {
    for name in &root.extensions_required {
        if !SUPPORTED_EXTENSIONS.contains(&name.as_str()) {
            return Err(ModelError::Unsupported(name.clone()));
        }
    }
    for name in &root.extensions_used {
        if !SUPPORTED_EXTENSIONS.contains(&name.as_str()) {
            warnings.push(Warning::IgnoredExtension(name.clone()));
        }
    }
    Ok(())
}

/// Bytes all buffers of one file may take together, whatever number of them there are.
const BUFFERS_TOTAL: u64 = BUFFER_LIMIT;

fn load_buffers<'a>(
    root: &json::Root,
    mut bin: Option<Cow<'a, [u8]>>,
    base_dir: Option<&Path>,
    total: u64,
) -> Result<Vec<Arc<Cow<'a, [u8]>>>, ModelError> {
    let mut buffers: Vec<Arc<Cow<[u8]>>> = Vec::with_capacity(root.buffers.len());
    // Buffers that point at the same file or carry the same data URI are read once.
    let mut by_file: HashMap<PathBuf, Arc<Cow<[u8]>>> = HashMap::new();
    let mut by_data: HashMap<&str, Arc<Cow<[u8]>>> = HashMap::new();
    let mut taken = 0u64;
    for (i, b) in root.buffers.iter().enumerate() {
        // The uncompressed fallback of meshopt views is never read: its views are decoded instead.
        if meshopt::is_fallback(b) {
            buffers.push(Arc::new(Cow::Borrowed(&[][..])));
            continue;
        }
        let want = usize::try_from(b.byte_length.0).unwrap_or(usize::MAX);
        let over = || bad(format!("the buffers together are more than {total} bytes"));
        let data: Arc<Cow<[u8]>> = match &b.uri {
            None => {
                Arc::new(bin.take().ok_or_else(|| {
                    bad(format!("buffer {i} has no URI and there is no BIN chunk"))
                })?)
            }
            Some(u) => {
                if let Some(same) = by_data.get(u.as_str()) {
                    Arc::clone(same)
                } else {
                    match uri::parse(u, base_dir).map_err(|e| bad(format!("buffer {i}: {e}")))? {
                        Uri::Data { bytes, .. } => {
                            taken = taken.saturating_add(bytes.len() as u64);
                            if taken > total {
                                return Err(over());
                            }
                            let data = Arc::new(Cow::Owned(bytes));
                            by_data.insert(u.as_str(), Arc::clone(&data));
                            data
                        }
                        Uri::File(path) => match by_file.get(&path) {
                            Some(same) => Arc::clone(same),
                            None => {
                                let left = total.saturating_sub(taken);
                                let bytes =
                                    resource::read(&path, left.min(BUFFER_LIMIT)).map_err(|e| {
                                        bad(format!(
                                            "cannot read buffer file {}: {e}",
                                            path.display()
                                        ))
                                    })?;
                                taken += bytes.len() as u64;
                                let data = Arc::new(Cow::Owned(bytes));
                                by_file.insert(path, Arc::clone(&data));
                                data
                            }
                        },
                        Uri::Unsupported => {
                            return Err(ModelError::Unsupported(
                                "buffers that are not data URIs or relative files".into(),
                            ));
                        }
                    }
                }
            }
        };
        if data.len() < want {
            return Err(bad(format!("buffer {i} is shorter than its byteLength")));
        }
        buffers.push(data);
    }
    Ok(buffers)
}

/// One primitive placed once: the primitive and where it goes.
struct Job<'a> {
    place: &'a Placement,
    prim: &'a Prim<'a>,
}

impl<'a> std::ops::Deref for Job<'a> {
    type Target = Prim<'a>;

    fn deref(&self) -> &Prim<'a> {
        self.prim
    }
}

/// A primitive that has something to draw: where its data is. Read once per mesh, however often
/// the mesh is placed.
struct Prim<'a> {
    mode: Mode,
    material: Option<u32>,
    pos: Acc<'a>,
    normal: Option<Acc<'a>>,
    uv: Option<Acc<'a>>,
    color: Option<Acc<'a>>,
    indices: Option<Acc<'a>>,
    vcount: usize,
    icount: usize,
}

/// How many triangle-list indices a primitive of `n` input indices makes.
fn triangle_indices(mode: Mode, n: usize) -> usize {
    match mode {
        Mode::Triangles => n / 3 * 3,
        _ => n.saturating_sub(2) * 3,
    }
}

/// True when an accessor's element count comes from bytes of the file (or is small enough to take
/// on trust: sparse values over an all-zero base).
fn backed(acc: &Acc) -> bool {
    !acc.zero || (acc.sparse.is_some() && acc.count <= MAX_UNBACKED_COUNT)
}

/// Vertices and indices one placement of each mesh adds, from the counts the file declares, so that
/// the limits can be checked while the node tree is walked and before anything is allocated.
fn mesh_costs(root: &json::Root, served: &HashSet<usize>) -> Vec<[usize; 2]> {
    // Elements of an accessor that is backed by data (see `backed`); 0 for the others, which the
    // geometry pass skips. A Draco stream backs the accessors it serves.
    let count = |i: Index<json::Accessor>| {
        root.accessors.get(i.value()).map_or(0, |a| {
            let n = usize::try_from(a.count.0).unwrap_or(usize::MAX);
            let backed = a.buffer_view.is_some()
                || served.contains(&i.value())
                || (a.sparse.is_some() && n <= MAX_UNBACKED_COUNT);
            if backed { n } else { 0 }
        })
    };
    root.meshes
        .iter()
        .map(|mesh| {
            let mut cost = [0usize; 2];
            for prim in &mesh.primitives {
                let Checked::Valid(mode) = prim.mode else {
                    continue;
                };
                if matches!(mode, Mode::Lines | Mode::LineLoop | Mode::LineStrip) {
                    continue;
                }
                let Some(&position) = prim.attributes.get(&Checked::Valid(Semantic::Positions))
                else {
                    continue;
                };
                let vertices = count(position);
                if mode == Mode::Points {
                    // Points are counted with the vertices; they have no indices.
                    cost[0] = cost[0].saturating_add(vertices);
                    continue;
                }
                let indices = triangle_indices(mode, prim.indices.map_or(vertices, count));
                if vertices > 0 && indices > 0 {
                    cost[0] = cost[0].saturating_add(vertices);
                    cost[1] = cost[1].saturating_add(indices);
                }
            }
            cost
        })
        .collect()
}

fn geometry(ctx: &mut Ctx, build: &mut MeshBuild) -> Result<(), ModelError> {
    let root = ctx.root;
    let served = draco::served_accessors(root);
    let placements = node::placements(
        root,
        &mesh_costs(root, &served),
        [MAX_VERTICES, MAX_INDICES],
    )?;
    let placed: Vec<usize> = (0..root.meshes.len())
        .filter(|&mesh| placements.uses[mesh] > 0)
        .collect();
    let draco = draco::decode(ctx, &placed)?;
    ctx.decoded.accessors = draco.accessors;
    ctx.decoded.lists = draco.lists;
    let ctx = &*ctx;
    let key = |s| Checked::Valid(s);
    let attribute = |p: &json::mesh::Primitive, s: Semantic| -> Result<Option<Acc>, ModelError> {
        p.attributes
            .get(&key(s))
            .map(|&i: &Index<json::Accessor>| ctx.accessor(i))
            .transpose()
    };

    // Every mesh that is placed is read once; its placements share the result.
    let mut prims: Vec<Vec<Prim>> = (0..root.meshes.len()).map(|_| Vec::new()).collect();
    let (mut not_triangles, mut no_positions, mut no_data) = (0usize, 0usize, 0usize);
    for (mesh, &uses) in placements.uses.iter().enumerate() {
        if uses == 0 {
            continue;
        }
        for prim in &root.meshes[mesh].primitives {
            let mode = match prim.mode {
                Checked::Valid(m) => m,
                Checked::Invalid => return Err(bad("a primitive has an unknown mode")),
            };
            // The faces of a Draco strip are served as a triangle list.
            let mode = if prim
                .indices
                .is_some_and(|i| ctx.decoded.lists.contains(&i.value()))
            {
                Mode::Triangles
            } else {
                mode
            };
            if matches!(mode, Mode::Lines | Mode::LineLoop | Mode::LineStrip) {
                not_triangles += uses;
                continue;
            }
            let Some(pos) = attribute(prim, Semantic::Positions)? else {
                no_positions += uses;
                continue;
            };
            let indices = prim.indices.map(|i| ctx.accessor(i)).transpose()?;
            // Positions and indices are what sizes are taken from: they must be backed by data.
            if !backed(&pos) || indices.as_ref().is_some_and(|a| !backed(a)) {
                no_data += uses;
                continue;
            }
            let vcount = pos.count;
            let icount = if mode == Mode::Points {
                // Indexed points: one point for each index.
                indices.as_ref().map_or(0, |a| a.count)
            } else {
                triangle_indices(mode, indices.as_ref().map_or(vcount, |a| a.count))
            };
            if vcount == 0 || (icount == 0 && mode != Mode::Points) {
                continue;
            }
            let mut color = attribute(prim, Semantic::Colors(0))?;
            if let Some(c) = &mut color
                && c.ctype != ComponentType::F32
            {
                // Integer colours are always unsigned normalised.
                c.normalized = true;
            }
            let material = prim
                .material
                .map(|m| m.value() as u32)
                .filter(|&m| (m as usize) < root.materials.len());
            prims[mesh].push(Prim {
                mode,
                material,
                pos,
                normal: attribute(prim, Semantic::Normals)?,
                uv: attribute(prim, Semantic::TexCoords(0))?,
                color,
                indices,
                vcount,
                icount,
            });
        }
    }
    let mut jobs: Vec<Job> = Vec::new();
    let mut point_jobs: Vec<Job> = Vec::new();
    let (mut vtotal, mut itotal, mut ptotal) = (0usize, 0usize, 0usize);
    for place in &placements.list {
        for prim in &prims[place.mesh] {
            let job = Job {
                place: &place.at,
                prim,
            };
            if prim.mode == Mode::Points {
                ptotal += if prim.icount > 0 {
                    prim.icount
                } else {
                    prim.vcount
                };
                point_jobs.push(job);
            } else {
                vtotal += prim.vcount;
                itotal += prim.icount;
                jobs.push(job);
            }
            if vtotal + ptotal > MAX_VERTICES || itotal > MAX_INDICES || ptotal > MAX_POINTS {
                return Err(bad("the model has too many vertices"));
            }
        }
    }
    for (count, what) in [
        (not_triangles, "line primitives"),
        (no_positions, "primitives without positions"),
        (
            no_data,
            "primitives whose positions or indices hold no data",
        ),
    ] {
        if count > 0 {
            build.warnings.push(Warning::Skipped {
                what: what.into(),
                count,
            });
        }
    }
    if jobs.is_empty() && point_jobs.is_empty() {
        return if not_triangles > 0 {
            Err(ModelError::Unsupported("line models".into()))
        } else {
            Err(ModelError::Empty)
        };
    }

    let mut vertices = vec![Vertex::default(); vtotal];
    let mut indices = vec![0u32; itotal];
    let mut work: Vec<(&Job, u32, &mut [Vertex], &mut [u32])> = Vec::with_capacity(jobs.len());
    let (mut v_rest, mut i_rest) = (&mut vertices[..], &mut indices[..]);
    let mut vbase = 0u32;
    for job in &jobs {
        let (v, vr) = v_rest.split_at_mut(job.vcount);
        let (i, ir) = i_rest.split_at_mut(job.icount);
        (v_rest, i_rest) = (vr, ir);
        work.push((job, vbase, v, i));
        vbase += job.vcount as u32;
    }
    if itotal / 3 > PARALLEL_MIN_TRIANGLES && work.len() > 1 {
        work.into_par_iter()
            .try_for_each(|(job, base, v, i)| fill_job(job, base, v, i))?;
    } else {
        for (job, base, v, i) in work {
            fill_job(job, base, v, i)?;
        }
    }

    let mut first_index = 0u32;
    for job in &jobs {
        let (count, material) = (job.icount as u32, job.material);
        match build.parts.last_mut() {
            Some(last) if last.material == material => last.index_count += count,
            _ => build.parts.push(Part {
                first_index,
                index_count: count,
                material,
            }),
        }
        first_index += count;
    }
    build.has_normals = jobs.iter().all(|j| j.normal.is_some());
    build.vertex_colors = jobs.iter().any(|j| j.color.is_some());
    build.vertices = vertices;
    build.indices = indices;
    build.points = read_points(&point_jobs)?;
    Ok(())
}

/// The points of every placement of every POINTS primitive.
fn read_points(jobs: &[Job]) -> Result<PointsBuild, ModelError> {
    let chunks: Vec<Vec<Point>> = jobs
        .par_iter()
        .map(|job| {
            let mut vertices = vec![Vertex::default(); job.vcount];
            fill_vertices(job, &mut vertices)?;
            let normal = job.normal.is_some();
            let point = |v: &Vertex| Point::new(v.position, v.color, normal.then_some(v.normal));
            let Some(acc) = &job.indices else {
                return Ok(vertices.iter().map(point).collect());
            };
            // Indexed points: the vertex each index names, in the order of the indices.
            let picks = read_indices(acc)?;
            if picks.iter().any(|&i| i as usize >= vertices.len()) {
                return Err(bad("an index points past the last vertex"));
            }
            Ok(picks
                .iter()
                .map(|&i| point(&vertices[i as usize]))
                .collect())
        })
        .collect::<Result<_, ModelError>>()?;
    Ok(PointsBuild {
        points: chunks.concat(),
        colors: jobs.iter().any(|j| j.color.is_some()),
    })
}

fn fill_job(
    job: &Job,
    base: u32,
    vertices: &mut [Vertex],
    indices: &mut [u32],
) -> Result<(), ModelError> {
    fill_vertices(job, vertices)?;
    write_indices(job, base, indices)?;
    if job.place.flip {
        indices
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .for_each(|t| t.swap(1, 2));
    }
    Ok(())
}

/// The attributes of a primitive placed once.
fn fill_vertices(job: &Job, vertices: &mut [Vertex]) -> Result<(), ModelError> {
    let place = job.place;
    fill::<3>(&job.pos, vertices, |v, p| v.position = place.point(p))?;
    if let Some(acc) = &job.normal {
        fill::<3>(acc, vertices, |v, n| v.normal = place.normal(n))?;
    }
    if let Some(acc) = &job.uv {
        fill::<2>(acc, vertices, |v, t| v.uv = t)?;
    }
    if let Some(acc) = &job.color {
        // The file holds linear colour; the vertex holds sRGB bytes with a linear alpha.
        let rgb = |c: &[f32]| {
            [
                linear_to_srgb_u8(c[0]),
                linear_to_srgb_u8(c[1]),
                linear_to_srgb_u8(c[2]),
            ]
        };
        match acc.ncomp {
            3 => fill::<3>(acc, vertices, |v, c| {
                let [r, g, b] = rgb(&c);
                v.color = [r, g, b, 255];
            })?,
            4 => fill::<4>(acc, vertices, |v, c| {
                let [r, g, b] = rgb(&c);
                v.color = [r, g, b, alpha_u8(c[3])];
            })?,
            _ => return Err(bad("COLOR_0 must be a vec3 or a vec4")),
        }
    }
    Ok(())
}

/// The triangle list of a primitive, offset by `base`, every index checked against the vertex count.
fn write_indices(job: &Job, base: u32, out: &mut [u32]) -> Result<(), ModelError> {
    let past_end = || bad("an index points past the last vertex");
    let vcount = job.vcount as u32;
    // The common case goes straight from the accessor into the output.
    if job.mode == Mode::Triangles {
        return match &job.indices {
            Some(acc) if acc.sparse.is_none() => {
                if fill_indices(acc, out, base)? >= vcount {
                    return Err(past_end());
                }
                Ok(())
            }
            Some(acc) => {
                let all = read_indices(acc)?;
                if all[..out.len()].iter().any(|&i| i >= vcount) {
                    return Err(past_end());
                }
                for (o, &i) in out.iter_mut().zip(&all) {
                    *o = base + i;
                }
                Ok(())
            }
            None => {
                for (i, o) in out.iter_mut().enumerate() {
                    *o = base + i as u32;
                }
                Ok(())
            }
        };
    }
    let source: Cow<[u32]> = match &job.indices {
        Some(acc) => Cow::Owned(read_indices(acc)?),
        None => Cow::Owned((0..vcount).collect()),
    };
    if source.iter().any(|&i| i >= vcount) {
        return Err(past_end());
    }
    let strip = job.mode == Mode::TriangleStrip;
    for (t, tri) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let [a, b, c] = if strip {
            // Every other triangle is reversed so that all of them face the same way.
            if t % 2 == 0 {
                [t, t + 1, t + 2]
            } else {
                [t + 1, t, t + 2]
            }
        } else {
            [t + 1, t + 2, 0]
        };
        tri[0] = base + source[a];
        tri[1] = base + source[b];
        tri[2] = base + source[c];
    }
    Ok(())
}
