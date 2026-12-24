//! The walk over the composed stage: transforms, visibility, purposes, material bindings and
//! skeleton bindings are resolved prim by prim, and every drawable prim becomes an item (a shape
//! and a matrix). Shapes are deduplicated by the specs their arrays come from, so a mesh that a
//! scene places many times is built once.

use std::collections::HashMap;

use super::geometry::MeshJob;
use super::layer::{NONE, Value};
use super::material::Materials;
use super::shapes;
use super::skin::{self, Pose};
use super::stage::Stage;
use super::xform::{self, ID, M4, mul};
use crate::model3d::color::linear_to_srgb_u8;
use crate::model3d::points::{MAX_POINTS, Point, PointsBuild};

/// Prims one walk visits at most.
const MAX_VISITS: usize = 1 << 20;
/// Most placements of shapes.
pub(super) const MAX_PLACEMENTS: usize = 1 << 18;
const MAX_DEPTH: usize = 256;
/// Array elements the instancers of a scene may read in all, and what each placement costs.
const MAX_WORK: usize = 1 << 24;

pub(super) enum Task {
    Mesh { job: MeshJob, pose: Option<usize> },
    Shape(shapes::Params),
}

#[derive(Clone)]
pub(super) struct Item {
    pub task: usize,
    pub matrix: M4,
    pub slots: Vec<Option<u32>>,
}

#[derive(Clone, Copy, Default)]
struct Context {
    /// The material of the nearest binding and whether it overrides the descendants'.
    binding: Option<(u32, bool)>,
    skeleton: Option<u32>,
    animation: Option<u32>,
}

#[derive(Default)]
pub(super) struct Left {
    pub curves: usize,
    pub over_budget: bool,
    pub skin_failed: usize,
}

pub(super) struct Walk<'s, 'a> {
    pub stage: &'s mut Stage<'a>,
    pub materials: Materials,
    pub tasks: Vec<Task>,
    pub items: Vec<Item>,
    pub poses: Vec<(Pose, M4)>,
    pub points: PointsBuild,
    pub left: Left,
    by_key: HashMap<Vec<(u32, u64)>, usize>,
    by_shape: HashMap<shapes::Params, usize>,
    pose_by: HashMap<(u32, Option<u32>), Option<usize>>,
    visits: usize,
    /// The instancers being expanded, so that none holds itself.
    expanding: Vec<u32>,
    /// What a prototype makes in its own space, once for each way it is bound.
    built: HashMap<(u32, Option<u32>), Vec<Item>>,
    work: usize,
}

fn text(v: Option<Value>) -> Option<String> {
    match v {
        Some(Value::S(s)) => Some(s),
        _ => None,
    }
}

impl<'s, 'a> Walk<'s, 'a> {
    pub fn new(stage: &'s mut Stage<'a>) -> Self {
        Self {
            stage,
            materials: Materials::default(),
            tasks: Vec::new(),
            items: Vec::new(),
            poses: Vec::new(),
            points: PointsBuild::default(),
            left: Left::default(),
            by_key: HashMap::new(),
            by_shape: HashMap::new(),
            pose_by: HashMap::new(),
            visits: 0,
            expanding: Vec::new(),
            built: HashMap::new(),
            work: 0,
        }
    }

    pub fn run(&mut self) {
        for c in self.stage.children(0) {
            self.visit(c, &ID, Context::default(), 0);
        }
    }

    /// The scene matrix of a prim: its own transform on its parent's.
    fn world(&mut self, prim: u32) -> M4 {
        let mut chain = Vec::new();
        let mut at = prim;
        while at != 0 && at != NONE && chain.len() < MAX_DEPTH {
            chain.push(at);
            at = self.stage.prims[at as usize].parent;
        }
        let mut m = ID;
        for &p in chain.iter().rev() {
            let (local, reset) = xform::local(self.stage, p);
            m = if reset { local } else { mul(&local, &m) };
        }
        m
    }

    fn visit(&mut self, prim: u32, parent: &M4, mut cx: Context, depth: usize) {
        self.visits += 1;
        if depth > MAX_DEPTH || self.visits > MAX_VISITS {
            self.left.over_budget = true;
            return;
        }
        let stage = &*self.stage;
        if !stage.active(prim) || !stage.is_defined(prim) {
            return;
        }
        let ty = stage.type_name(prim);
        if matches!(
            ty.as_str(),
            "Material"
                | "Shader"
                | "NodeGraph"
                | "SkelAnimation"
                | "Skeleton"
                | "BlendShape"
                | "GeomSubset"
                | "Camera"
                | "Light"
                | "DistantLight"
                | "DomeLight"
                | "SphereLight"
                | "RectLight"
                | "DiskLight"
                | "CylinderLight"
        ) {
            return;
        }
        if text(stage.attr(prim, "visibility").map(|a| a.value)).as_deref() == Some("invisible") {
            return;
        }
        if matches!(
            text(stage.attr(prim, "purpose").map(|a| a.value)).as_deref(),
            Some("proxy" | "guide")
        ) {
            return;
        }
        let (local, reset) = xform::local(stage, prim);
        let world = if reset { local } else { mul(&local, parent) };
        self.bindings(prim, &mut cx);
        match ty.as_str() {
            "Mesh" => self.mesh(prim, &world, &cx),
            "Points" => self.cloud(prim, &world),
            "Cube" | "Sphere" | "Cylinder" | "Cone" | "Capsule" | "Plane" => {
                self.implicit(prim, &ty, &world, &cx)
            }
            "PointInstancer" => {
                self.instancer(prim, &world, &cx, depth);
                return;
            }
            "BasisCurves" | "NurbsCurves" | "NurbsPatch" | "HermiteCurves" => {
                self.left.curves += 1;
            }
            _ => {}
        }
        if ty != "Mesh" {
            for c in self.stage.children(prim) {
                self.visit(c, &world, cx, depth + 1);
            }
        }
    }

    /// Updates the material and skeleton the prim and its descendants use.
    fn bindings(&mut self, prim: u32, cx: &mut Context) {
        for name in ["material:binding:preview", "material:binding"] {
            let targets = self.stage.targets(prim, name);
            if let Some(first) = targets.first() {
                let strong = self
                    .stage
                    .prop_nodes(prim, name)
                    .find_map(|(s, n)| self.stage.layer(s.layer).field(n, "bindMaterialAs"))
                    .is_some_and(|v| matches!(v, Value::S(s) if s == "strongerThanDescendants"));
                if !cx.binding.is_some_and(|(_, strong)| strong) {
                    let found = self.stage.prim_at(first);
                    cx.binding = found.map(|m| (m, strong));
                }
                break;
            }
        }
        if let Some(t) = self.stage.targets(prim, "skel:skeleton").first().cloned() {
            cx.skeleton = self.stage.prim_at(&t);
        }
        if let Some(t) = self
            .stage
            .targets(prim, "skel:animationSource")
            .first()
            .cloned()
        {
            cx.animation = self.stage.prim_at(&t);
        }
    }

    /// The key of the arrays a mesh is built from: the spec each one comes from.
    fn key(&self, prim: u32, names: &[String]) -> Vec<(u32, u64)> {
        names
            .iter()
            .map(|n| {
                self.stage
                    .prop_nodes(prim, n)
                    .find_map(|(s, node)| {
                        let id = self.stage.layer(s.layer).value_identity(node)?;
                        Some((s.layer, id))
                    })
                    .unwrap_or((NONE, u64::from(NONE)))
            })
            .collect()
    }

    fn mesh(&mut self, prim: u32, world: &M4, cx: &Context) {
        let double_sided = self
            .stage
            .attr(prim, "doubleSided")
            .and_then(|a| a.value.as_bool())
            .unwrap_or(false);
        let slot0 = cx
            .binding
            .and_then(|(m, _)| self.materials.get(self.stage, m, double_sided));
        let mut slots = vec![slot0];
        let mut subsets = Vec::new();
        for c in self.stage.children(prim) {
            if self.stage.type_name(c) != "GeomSubset" || self.stage.attr(c, "indices").is_none() {
                continue;
            }
            let target = self.stage.targets(c, "material:binding:preview");
            let target = if target.is_empty() {
                self.stage.targets(c, "material:binding")
            } else {
                target
            };
            let Some(path) = target.first() else { continue };
            let material = self
                .stage
                .prim_at(path)
                .and_then(|m| self.materials.get(self.stage, m, double_sided));
            subsets.push(c);
            slots.push(material.or(slot0));
        }
        let uv = slot0
            .and_then(|m| self.materials.uv.get(m as usize).cloned())
            .unwrap_or_else(|| "st".into());
        let display_color = slots.iter().all(Option::is_none);

        // The pose, when the mesh is skinned.
        let skinned = cx.skeleton.filter(|_| {
            self.stage
                .attr(prim, "primvars:skel:jointIndices")
                .is_some()
        });
        let (pose, matrix) = match skinned.and_then(|s| self.pose_of(s, cx.animation)) {
            Some(p) => (Some(p), self.poses[p].1),
            None => {
                if skinned.is_some() {
                    self.left.skin_failed += 1;
                }
                (None, *world)
            }
        };

        let mut names: Vec<String> = [
            "points",
            "faceVertexCounts",
            "faceVertexIndices",
            "orientation",
            "subdivisionScheme",
            "holeIndices",
            "normals",
            "primvars:normals",
            "primvars:normals:indices",
            "primvars:st",
            "primvars:st:indices",
            "primvars:displayColor",
            "primvars:skel:jointIndices",
            "primvars:skel:jointWeights",
            "primvars:skel:geomBindTransform",
            "skel:joints",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if uv != "st" {
            names.push(format!("primvars:{uv}"));
            names.push(format!("primvars:{uv}:indices"));
        }
        let mut key = self.key(prim, &names);
        for &s in &subsets {
            key.extend(self.key(s, &["indices".to_string()]));
        }
        key.push((pose.map_or(NONE, |p| p as u32), u64::from(display_color)));
        let task = match self.by_key.get(&key) {
            Some(&t) => t,
            None => {
                self.tasks.push(Task::Mesh {
                    job: MeshJob {
                        prim,
                        uv,
                        subsets,
                        display_color,
                    },
                    pose,
                });
                self.by_key.insert(key, self.tasks.len() - 1);
                self.tasks.len() - 1
            }
        };
        self.push(Item {
            task,
            matrix,
            slots,
        });
    }

    fn push(&mut self, item: Item) {
        if self.items.len() >= MAX_PLACEMENTS {
            self.left.over_budget = true;
        } else {
            self.items.push(item);
        }
    }

    /// The pose of a skeleton and the matrix its meshes are placed by.
    fn pose_of(&mut self, skeleton: u32, animation: Option<u32>) -> Option<usize> {
        let anim = animation.or_else(|| {
            let t = self.stage.targets(skeleton, "skel:animationSource");
            t.first().and_then(|p| self.stage.prim_at(p))
        });
        if let Some(&known) = self.pose_by.get(&(skeleton, anim)) {
            return known;
        }
        let made = skin::pose(self.stage, skeleton, anim).map(|p| {
            let world = self.world(skeleton);
            self.poses.push((p, world));
            self.poses.len() - 1
        });
        self.pose_by.insert((skeleton, anim), made);
        made
    }

    fn implicit(&mut self, prim: u32, kind: &str, world: &M4, cx: &Context) {
        let double_sided = self
            .stage
            .attr(prim, "doubleSided")
            .and_then(|a| a.value.as_bool())
            .unwrap_or(false);
        let slot = cx
            .binding
            .and_then(|(m, _)| self.materials.get(self.stage, m, double_sided));
        let params = shapes::params(self.stage, prim, kind);
        let task = match self.by_shape.get(&params) {
            Some(&t) => t,
            None => {
                self.tasks.push(Task::Shape(params.clone()));
                self.by_shape.insert(params, self.tasks.len() - 1);
                self.tasks.len() - 1
            }
        };
        self.push(Item {
            task,
            matrix: *world,
            slots: vec![slot],
        });
    }

    fn cloud(&mut self, prim: u32, world: &M4) {
        let Some(Value::Fs(3, positions)) = self.stage.attr(prim, "points").map(|a| a.value) else {
            return;
        };
        let n = positions.len() / 3;
        if self.points.points.len() + n > MAX_POINTS {
            self.left.over_budget = true;
            return;
        }
        let colors = match self
            .stage
            .attr(prim, "primvars:displayColor")
            .map(|a| a.value)
        {
            Some(Value::Fs(3, c)) if c.len() / 3 == n || c.len() == 3 => Some(c),
            _ => None,
        };
        let normals = match self.stage.attr(prim, "normals").map(|a| a.value) {
            Some(Value::Fs(3, c)) if c.len() / 3 == n => Some(c),
            _ => None,
        };
        self.points.colors |= colors.is_some();
        let flat = world == &ID;
        for i in 0..n {
            let p = [
                f64::from(positions[i * 3]),
                f64::from(positions[i * 3 + 1]),
                f64::from(positions[i * 3 + 2]),
            ];
            let p = if flat { p } else { xform::point(world, p) };
            let color = colors.as_ref().map_or(Point::GREY, |c| {
                let k = if c.len() == 3 { 0 } else { i * 3 };
                [
                    linear_to_srgb_u8(c[k]),
                    linear_to_srgb_u8(c[k + 1]),
                    linear_to_srgb_u8(c[k + 2]),
                    255,
                ]
            });
            let normal = normals
                .as_ref()
                .map(|c| [c[i * 3], c[i * 3 + 1], c[i * 3 + 2]]);
            self.points.points.push(Point::new(
                [p[0] as f32, p[1] as f32, p[2] as f32],
                color,
                normal,
            ));
        }
    }

    fn instancer(&mut self, prim: u32, world: &M4, cx: &Context, depth: usize) {
        if self.expanding.contains(&prim) || self.expanding.len() >= 16 {
            self.left.over_budget = true;
            return;
        }
        let get = |s: &Stage, n: &str| s.attr(prim, n).map(|a| a.value);
        let Some(Value::Is(index)) = get(self.stage, "protoIndices") else {
            return;
        };
        let Some(Value::Fs(3, pos)) = get(self.stage, "positions") else {
            return;
        };
        self.work += index.len() + pos.len() / 3;
        if self.work > MAX_WORK {
            self.left.over_budget = true;
            return;
        }
        let orient =
            match get(self.stage, "orientationsf").or_else(|| get(self.stage, "orientations")) {
                Some(Value::Fs(4, o)) => Some(o),
                _ => None,
            };
        // Instances that are hidden: by the `ids` they carry, else by their place in the list.
        let ints = |v: Option<Value>| -> Option<Vec<i64>> {
            match v? {
                Value::Is(v) => Some(v.into_iter().map(i64::from).collect()),
                Value::Ls(v) => Some(v),
                _ => None,
            }
        };
        let ids = ints(get(self.stage, "ids")).filter(|ids| ids.len() == index.len());
        let hidden: std::collections::HashSet<i64> = ints(get(self.stage, "invisibleIds"))
            .unwrap_or_default()
            .into_iter()
            .collect();
        let scales = match get(self.stage, "scales") {
            Some(Value::Fs(3, s)) => Some(s),
            _ => None,
        };
        let protos: Vec<Option<u32>> = self
            .stage
            .targets(prim, "prototypes")
            .iter()
            .map(|p| self.stage.prim_at(p))
            .collect();
        // Each prototype once, in its own space.
        let mut built: HashMap<i32, Vec<Item>> = HashMap::new();
        for &k in index.iter().take(MAX_PLACEMENTS) {
            if built.contains_key(&k) {
                continue;
            }
            let Some(Some(proto)) = usize::try_from(k).ok().and_then(|k| protos.get(k)) else {
                built.insert(k, Vec::new());
                continue;
            };
            let key = (*proto, cx.binding.map(|b| b.0));
            let items = match self.built.get(&key) {
                Some(items) => items.clone(),
                None => {
                    let start = self.items.len();
                    self.expanding.push(prim);
                    self.visit(*proto, &ID, *cx, depth + 1);
                    self.expanding.pop();
                    let items = self.items.split_off(start);
                    self.built.insert(key, items.clone());
                    items
                }
            };
            built.insert(k, items);
        }
        let at = |v: &[f32], i: usize, n: usize| -> Option<Vec<f64>> {
            v.get(i * n..(i + 1) * n)
                .map(|s| s.iter().map(|&x| f64::from(x)).collect())
        };
        for (i, k) in index.iter().enumerate() {
            let Some(p) = at(&pos, i, 3) else { break };
            let id = ids.as_ref().map_or(i as i64, |ids| ids[i]);
            if hidden.contains(&id) {
                continue;
            }
            let mut m = ID;
            if let Some(s) = scales.as_deref().and_then(|s| at(s, i, 3)) {
                m = xform::scale([s[0], s[1], s[2]]);
            }
            if let Some(q) = orient.as_deref().and_then(|o| at(o, i, 4)) {
                m = mul(&m, &xform::quaternion([q[0], q[1], q[2], q[3]]));
            }
            m = mul(&m, &xform::translation([p[0], p[1], p[2]]));
            let m = mul(&m, world);
            for it in built.get(k).into_iter().flatten() {
                self.push(Item {
                    task: it.task,
                    matrix: mul(&it.matrix, &m),
                    slots: it.slots.clone(),
                });
            }
            if self.left.over_budget {
                break;
            }
        }
    }
}
