//! What to draw and in which order, worked out once when the scene arrives so a frame allocates
//! nothing: opaque and masked parts grouped by material, blended parts kept apart to be sorted
//! back to front by the position of their centre. Both renderers (OpenGL in core, Direct3D in the
//! Windows app) draw this plan, so the order cannot differ between them.

use super::{AlphaMode, Scene};

/// A range of the index buffer drawn with one material slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// Index into the material block buffer: `scene.materials.len()` is the default material.
    pub slot: u32,
    pub first_index: u32,
    pub index_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blended {
    pub run: Run,
    pub center: [f32; 3],
}

#[derive(Debug, Default)]
pub struct DrawPlan {
    /// Opaque and masked runs sorted by material, neighbours of one material merged.
    pub opaque: Vec<Run>,
    pub blended: Vec<Blended>,
    /// Scratch of [`Self::sort_blended`]: `(squared distance, index into blended)`.
    order: Vec<(f32, u32)>,
}

impl DrawPlan {
    pub fn build(scene: &Scene) -> Self {
        let default_slot = scene.materials.len() as u32;
        let mut opaque: Vec<Run> = Vec::new();
        let mut blended = Vec::new();
        for part in &scene.parts {
            let first = part.first_index as usize;
            // Whole triangles inside the index buffer only.
            let end = first
                .saturating_add(part.index_count as usize)
                .min(scene.indices.len());
            let count = end.saturating_sub(first) / 3 * 3;
            if count == 0 {
                continue;
            }
            let slot = part
                .material
                .filter(|&m| (m as usize) < scene.materials.len())
                .unwrap_or(default_slot);
            let run = Run {
                slot,
                first_index: part.first_index,
                index_count: count as u32,
            };
            let alpha = scene
                .materials
                .get(slot as usize)
                .map_or(AlphaMode::Opaque, |m| m.alpha);
            if alpha == AlphaMode::Blend {
                blended.push(Blended {
                    run,
                    center: center_of(scene, first, first + count),
                });
            } else {
                opaque.push(run);
            }
        }
        opaque.sort_by_key(|r| (r.slot, r.first_index));
        let mut merged: Vec<Run> = Vec::with_capacity(opaque.len());
        for run in opaque {
            match merged.last_mut() {
                Some(last)
                    if last.slot == run.slot
                        && last.first_index + last.index_count == run.first_index =>
                {
                    last.index_count += run.index_count;
                }
                _ => merged.push(run),
            }
        }
        let order = Vec::with_capacity(blended.len());
        Self {
            opaque: merged,
            blended,
            order,
        }
    }

    /// Orders the blended runs far to near for an eye; the result is `order()`.
    pub fn sort_blended(&mut self, eye: [f32; 3]) {
        self.order.clear();
        for (i, b) in self.blended.iter().enumerate() {
            let d: f32 = (0..3).map(|k| (b.center[k] - eye[k]).powi(2)).sum();
            self.order
                .push((if d.is_nan() { 0.0 } else { d }, i as u32));
        }
        // Ties keep the order of the file, so the picture does not flicker.
        self.order
            .sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    }

    /// The blended runs in drawing order (after [`Self::sort_blended`]).
    pub fn sorted_blended(&self) -> impl Iterator<Item = &Run> {
        self.order
            .iter()
            .map(|&(_, i)| &self.blended[i as usize].run)
    }
}

/// The middle of the box around the vertices a range of indices uses.
fn center_of(scene: &Scene, from: usize, to: usize) -> [f32; 3] {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for &i in &scene.indices[from..to] {
        let Some(v) = scene.vertices.get(i as usize) else {
            continue;
        };
        for k in 0..3 {
            if v.position[k].is_finite() {
                min[k] = min[k].min(v.position[k]);
                max[k] = max[k].max(v.position[k]);
            }
        }
    }
    std::array::from_fn(|k| {
        if min[k] <= max[k] {
            0.5 * (min[k] + max[k])
        } else {
            0.0
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{Bounds, Material, ModelFormat, Part, UpAxis, Vertex};

    fn scene(parts: Vec<Part>, materials: Vec<Material>, triangles: usize) -> Scene {
        // One triangle per three indices, at x = its number.
        let vertices: Vec<Vertex> = (0..triangles * 3)
            .map(|i| Vertex {
                position: [(i / 3) as f32, 0.0, 0.0],
                ..Vertex::default()
            })
            .collect();
        Scene {
            format: ModelFormat::Stl,
            indices: (0..vertices.len() as u32).collect(),
            vertices,
            parts,
            materials,
            textures: vec![],
            bounds: Bounds::default(),
            up: UpAxis::Y,
            warnings: vec![],
            vertex_colors: false,
            points: Vec::new(),
            cloud: Default::default(),
        }
    }

    fn part(first: u32, count: u32, material: Option<u32>) -> Part {
        Part {
            first_index: first,
            index_count: count,
            material,
        }
    }

    #[test]
    fn parts_of_one_material_are_grouped_and_neighbours_merge() {
        let materials = vec![Material::default(), Material::default()];
        let s = scene(
            vec![
                part(0, 3, Some(1)),
                part(3, 3, Some(0)),
                part(6, 3, Some(1)),
                part(9, 3, Some(0)),
                part(12, 3, Some(0)),
            ],
            materials,
            5,
        );
        let plan = DrawPlan::build(&s);
        assert_eq!(
            plan.opaque,
            vec![
                Run {
                    slot: 0,
                    first_index: 3,
                    index_count: 3
                },
                Run {
                    slot: 0,
                    first_index: 9,
                    index_count: 6
                },
                Run {
                    slot: 1,
                    first_index: 0,
                    index_count: 3
                },
                Run {
                    slot: 1,
                    first_index: 6,
                    index_count: 3
                },
            ]
        );
    }

    #[test]
    fn the_default_material_is_the_slot_after_the_scene_materials() {
        let s = scene(
            vec![part(0, 3, None), part(3, 3, Some(99))],
            vec![Material::default()],
            2,
        );
        let plan = DrawPlan::build(&s);
        assert_eq!(
            plan.opaque,
            vec![Run {
                slot: 1,
                first_index: 0,
                index_count: 6
            }]
        );
    }

    #[test]
    fn ranges_are_clamped_to_whole_triangles_inside_the_buffer() {
        let s = scene(vec![part(3, 100, None), part(60, 3, None)], vec![], 2);
        let plan = DrawPlan::build(&s);
        assert_eq!(
            plan.opaque,
            vec![Run {
                slot: 0,
                first_index: 3,
                index_count: 3
            }]
        );
    }

    #[test]
    fn blended_parts_go_far_to_near_and_ties_keep_the_file_order() {
        let blend = Material {
            alpha: AlphaMode::Blend,
            ..Material::default()
        };
        let s = scene(
            vec![
                part(0, 3, Some(0)),
                part(3, 3, Some(0)),
                part(6, 3, Some(0)),
                part(9, 3, Some(0)),
            ],
            vec![blend],
            4,
        );
        let mut plan = DrawPlan::build(&s);
        assert!(plan.opaque.is_empty());
        // Triangle n sits at x = n: from x = 10 the order is 0, 1, 2, 3 (far to near);
        // from x = -10 it is 3, 2, 1, 0.
        plan.sort_blended([10.0, 0.0, 0.0]);
        let firsts: Vec<u32> = plan.sorted_blended().map(|r| r.first_index).collect();
        assert_eq!(firsts, [0, 3, 6, 9]);
        plan.sort_blended([-10.0, 0.0, 0.0]);
        let firsts: Vec<u32> = plan.sorted_blended().map(|r| r.first_index).collect();
        assert_eq!(firsts, [9, 6, 3, 0]);
        plan.sort_blended([1.5, 0.0, 0.0]);
        // The parts at x = 0 and x = 3 are equally far, so are those at 1 and 2: the earlier part of
        // a tie is drawn first.
        let firsts: Vec<u32> = plan.sorted_blended().map(|r| r.first_index).collect();
        assert_eq!(firsts, [0, 9, 3, 6]);
    }
}
