//! Which objects of the file are shown and where they stand: the active scene, its visible
//! objects, parents, instanced collections, and the modifiers and object types that cannot be
//! shown without Blender.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::super::math::{IDENTITY, Mat4, multiply};
use super::file::{File, Rec};

/// Deepest chain of parents, and of collections inside instanced collections.
const MAX_DEPTH: usize = 32;
/// Most objects placed (instances of collections count each).
const MAX_PLACED: usize = 1 << 18;
/// Most distinct objects looked at in a collection tree.
const MAX_OBJECTS: usize = 1 << 20;
/// Most objects and collections visited while placing instances of collections, however they
/// nest: a collection may show itself through empties, and each level multiplies the visits.
const MAX_VISITS: usize = 1 << 21;

const OB_MESH: i64 = 1;
const OB_EMPTY: i64 = 0;
/// `Object::restrictflag`: hidden in the viewport.
const OB_HIDE_VIEWPORT: i64 = 1;
/// `Object::transflag`: the empty shows a collection.
const OB_DUPLICOLLECTION: i64 = 1 << 8;
/// `Base::flag`: hidden with the eye of the outliner.
const BASE_HIDDEN: i64 = 1 << 8;
/// `LayerCollection::flag`.
/// The eye of a collection in the outliner: bit 7 today, bit 3 in the first 2.8 files.
const LAYER_COLLECTION_HIDE: i64 = (1 << 7) | (1 << 3);
const LAYER_COLLECTION_EXCLUDE: i64 = 1 << 4;
/// `Collection::flag`: the monitor of the outliner is off.
const COLLECTION_HIDE_VIEWPORT: i64 = 1;
/// `ModifierData::mode`: the modifier works in the viewport.
const MODIFIER_REALTIME: i64 = 1;
/// Longest name of a modifier shown, and most names kept.
const MAX_NAME: usize = 32;
pub(crate) const MAX_NAMES: usize = 5;

/// A mesh object and its matrix.
pub(crate) struct Placed<'f, 'a> {
    pub object: Rec<'f, 'a>,
    pub matrix: Mat4,
}

/// What the file has that cannot be shown.
#[derive(Default)]
pub(crate) struct Missing {
    /// Objects with a modifier or of a kind that needs Blender.
    pub objects: u32,
    /// The names of what is missing, in the order they were met, without repeats.
    pub names: Vec<String>,
}

impl Missing {
    fn note(&mut self, name: String) {
        if self.names.len() < MAX_NAMES && !self.names.contains(&name) {
            self.names.push(name);
        }
    }
}

pub(crate) struct Collected<'f, 'a> {
    pub placed: Vec<Placed<'f, 'a>>,
    pub missing: Missing,
    /// Objects left out because a limit was reached.
    pub skipped: usize,
    /// Objects and collections visited while placing, and collections walked to find the scene's
    /// objects: the work done, for the tests.
    pub visits: usize,
    pub scene_work: usize,
}

/// The scene Blender had open: the one the file's global block names, else the first.
fn active_scene<'f, 'a>(file: &'f File<'a>) -> Option<Rec<'f, 'a>> {
    if let Some(g) = file.block_rec(b"GLOB", "FileGlobal")
        && let Some(scene) = g.target_of("curscene", "Scene")
    {
        return Some(scene);
    }
    file.blocks
        .iter()
        .filter(|b| b.code == *b"SC\0\0")
        .find_map(|b| file.id_rec(b.old, "Scene"))
}

fn global_view_layer<'f, 'a>(file: &'f File<'a>) -> Option<Rec<'f, 'a>> {
    file.block_rec(b"GLOB", "FileGlobal")?
        .target_of("cur_view_layer", "ViewLayer")
}

fn rotation(rotmode: i64, ob: &Rec) -> Mat4 {
    let axis = |a: usize, angle: f32| -> Mat4 {
        let (s, c) = angle.sin_cos();
        let mut m = IDENTITY;
        let (u, v) = ((a + 1) % 3, (a + 2) % 3);
        m[u * 4 + u] = c;
        m[u * 4 + v] = s;
        m[v * 4 + u] = -s;
        m[v * 4 + v] = c;
        m
    };
    let add = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    match rotmode {
        // Quaternion.
        0 => {
            let q = ob.f32s::<4>("quat").unwrap_or([1.0, 0.0, 0.0, 0.0]);
            let d = ob.f32s::<4>("dquat").unwrap_or([1.0, 0.0, 0.0, 0.0]);
            quaternion(mul_q(norm_q(d), norm_q(q)))
        }
        // Axis and angle, then the delta turn.
        -1 => {
            let turn = |axis: &str, angle: &str| -> Mat4 {
                let v = ob.f32s::<3>(axis).unwrap_or([0.0, 1.0, 0.0]);
                let angle = ob.f32(angle).unwrap_or(0.0);
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                if l > 0.0 && l.is_finite() {
                    let (s, c) = (angle / 2.0).sin_cos();
                    let k = s / l;
                    quaternion([c, v[0] * k, v[1] * k, v[2] * k])
                } else {
                    IDENTITY
                }
            };
            multiply(&turn("drotAxis", "drotAngle"), &turn("rotAxis", "rotAngle"))
        }
        // Euler angles, in the order the mode names.
        mode => {
            let e = add(
                ob.f32s::<3>("rot").unwrap_or([0.0; 3]),
                ob.f32s::<3>("drot").unwrap_or([0.0; 3]),
            );
            let order: [usize; 3] = match mode {
                2 => [0, 2, 1],
                3 => [1, 0, 2],
                4 => [1, 2, 0],
                5 => [2, 0, 1],
                6 => [2, 1, 0],
                _ => [0, 1, 2],
            };
            // The first axis turns first.
            order
                .iter()
                .fold(IDENTITY, |m, &a| multiply(&axis(a, e[a]), &m))
        }
    }
}

type Quat = [f32; 4];

fn norm_q(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l > 0.0 && l.is_finite() {
        q.map(|x| x / l)
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

/// `a * b` (b applies first), w first.
fn mul_q(a: Quat, b: Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

fn quaternion(q: Quat) -> Mat4 {
    let [w, x, y, z] = q;
    let mut m = IDENTITY;
    m[0] = 1.0 - 2.0 * (y * y + z * z);
    m[1] = 2.0 * (x * y + z * w);
    m[2] = 2.0 * (x * z - y * w);
    m[4] = 2.0 * (x * y - z * w);
    m[5] = 1.0 - 2.0 * (x * x + z * z);
    m[6] = 2.0 * (y * z + x * w);
    m[8] = 2.0 * (x * z + y * w);
    m[9] = 2.0 * (y * z - x * w);
    m[10] = 1.0 - 2.0 * (x * x + y * y);
    m
}

/// The matrix of an object relative to its parent: location, rotation and scale, each with its
/// delta.
fn local_matrix(ob: &Rec) -> Mat4 {
    let loc = ob.f32s::<3>("loc").unwrap_or([0.0; 3]);
    let dloc = ob.f32s::<3>("dloc").unwrap_or([0.0; 3]);
    let size = ob
        .f32s::<3>("size")
        .or_else(|| ob.f32s::<3>("scale"))
        .unwrap_or([1.0; 3]);
    let dscale = ob.f32s::<3>("dscale").unwrap_or([1.0; 3]);
    let mut m = rotation(ob.int("rotmode"), ob);
    for k in 0..3 {
        let s = size[k] * dscale[k];
        for r in 0..3 {
            m[k * 4 + r] *= s;
        }
        m[12 + k] = loc[k] + dloc[k];
    }
    m
}

/// The matrix of an object in the world: its own, after its parent's and the inverse the parent had
/// when the link was made. A parent that is a bone or a vertex counts as the object.
fn world_matrix(ob: &Rec, depth: usize) -> Mat4 {
    let local = local_matrix(ob);
    if depth >= MAX_DEPTH {
        return local;
    }
    let Some(parent) = ob.target("parent") else {
        return local;
    };
    let inverse = ob.f32s::<16>("parentinv").unwrap_or(IDENTITY);
    multiply(
        &world_matrix(&parent, depth + 1),
        &multiply(&inverse, &local),
    )
}

/// The friendly name of the kind of object, for the kinds that need Blender to be turned into a
/// mesh.
fn kind_name(ty: i64) -> Option<&'static str> {
    Some(match ty {
        4 => "Text",
        5 => "Curve",
        6 => "Surface",
        7 => "Metaball",
        26 | 32 => "Grease Pencil",
        27 => "Hair Curves",
        28 => "Point Cloud",
        29 => "Volume",
        _ => return None,
    })
}

/// `SubsurfModifierData` as `Subdivision`. The name comes from the file and reaches the screen, so
/// only plain letters, digits and spaces (at most 32) are taken; anything else has no name.
pub(crate) fn modifier_name(struct_name: &str) -> Option<String> {
    let base = struct_name
        .strip_suffix("ModifierData")
        .unwrap_or(struct_name);
    match base {
        "Subsurf" => return Some("Subdivision".into()),
        "Nodes" => return Some("Geometry Nodes".into()),
        "Multires" => return Some("Multiresolution".into()),
        "ParticleSystem" => return Some("Particle System".into()),
        _ => {}
    }
    if base.is_empty() || !base.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let mut out = String::new();
    for (i, c) in base.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push(' ');
        }
        out.push(c);
    }
    (out.len() <= MAX_NAME).then_some(out)
}

/// Modifiers that change the look of a mesh without moving its surface, or work only in other
/// places.
fn is_shape_neutral(struct_name: &str) -> bool {
    matches!(
        struct_name
            .strip_suffix("ModifierData")
            .unwrap_or(struct_name),
        "Triangulate"
            | "WeightedNormal"
            | "NormalEdit"
            | "DataTransfer"
            | "UVProject"
            | "UVWarp"
            | "WeightVGEdit"
            | "WeightVGMix"
            | "WeightVGProximity"
            | "VertexWeightEdit"
            | "VertexWeightMix"
            | "VertexWeightProximity"
            | "Collision"
            | "MeshCache"
            | "MeshSequenceCache"
            | "Fluid"
            | "Surface"
            | "None"
    )
}

/// The first visible objects of the scene: those of the collections the view layer shows.
fn scene_objects<'f, 'a>(
    file: &'f File<'a>,
    scene: &Rec<'f, 'a>,
    work: &mut usize,
) -> Vec<Rec<'f, 'a>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let master = scene.ptr("master_collection");
    if master == 0 {
        // Before 2.8 the scene lists its bases, with a layer mask.
        let layers = scene.int("lay");
        for base in scene.list("base") {
            if let Some(ob) = base.target("object")
                && (layers == 0 || base.int("lay") & layers != 0 || ob.int("lay") & layers != 0)
                && ob.int("restrictflag") & OB_HIDE_VIEWPORT == 0
            {
                out.push(ob);
            }
        }
        return out;
    }
    let layer = global_view_layer(file).or_else(|| scene.list("view_layers").into_iter().next());
    // The bases of the view layer: an object without one is not in the layer, a hidden one is
    // not shown.
    let bases: Option<HashMap<u64, i64>> = layer.as_ref().map(|l| {
        l.list("object_bases")
            .iter()
            .map(|b| (b.ptr("object"), b.int("flag")))
            .collect()
    });
    let mut stack: Vec<(Rec<'f, 'a>, bool, usize)> = Vec::new();
    // A layer collection reached twice in the same state adds nothing the first visit did not.
    let mut visited: HashSet<(usize, bool)> = HashSet::new();
    let mut visited_collections: HashSet<usize> = HashSet::new();
    match &layer {
        Some(l) => {
            for lc in l.list("layer_collections") {
                stack.push((lc, false, 0));
            }
        }
        None => {
            if let Some(c) = scene.target_of("master_collection", "Collection") {
                collect_plain(&c, &mut out, &mut seen, &mut visited_collections, work, 0);
                return out;
            }
        }
    }
    while let Some((lc, hidden, depth)) = stack.pop() {
        if depth > MAX_DEPTH || lc.int("flag") & LAYER_COLLECTION_EXCLUDE != 0 {
            continue;
        }
        let collection = lc.target("collection");
        let hidden = hidden
            || lc.int("flag") & LAYER_COLLECTION_HIDE != 0
            || collection
                .as_ref()
                .is_some_and(|c| c.int("flag") & COLLECTION_HIDE_VIEWPORT != 0);
        if !visited.insert((lc.data.as_ptr() as usize, hidden)) {
            continue;
        }
        *work += 1;
        if !hidden && let Some(c) = &collection {
            for entry in c.list("gobject") {
                let address = entry.ptr("ob");
                let Some(ob) = entry.target_of("ob", "Object") else {
                    continue;
                };
                let based = bases
                    .as_ref()
                    .is_none_or(|b| b.get(&address).is_some_and(|f| f & BASE_HIDDEN == 0));
                if based
                    && ob.int("restrictflag") & OB_HIDE_VIEWPORT == 0
                    && seen.insert(address)
                    && seen.len() <= MAX_OBJECTS
                {
                    out.push(ob);
                }
            }
        }
        // Children are pushed in reverse so the first is visited first.
        for child in lc.list("layer_collections").into_iter().rev() {
            stack.push((child, hidden, depth + 1));
        }
    }
    out
}

/// The objects of a collection tree, without the view layer (a file with no layer to ask).
fn collect_plain<'f, 'a>(
    collection: &Rec<'f, 'a>,
    out: &mut Vec<Rec<'f, 'a>>,
    seen: &mut HashSet<u64>,
    visited: &mut HashSet<usize>,
    work: &mut usize,
    depth: usize,
) {
    if depth > MAX_DEPTH
        || collection.int("flag") & COLLECTION_HIDE_VIEWPORT != 0
        || !visited.insert(collection.data.as_ptr() as usize)
    {
        return;
    }
    *work += 1;
    for entry in collection.list("gobject") {
        let address = entry.ptr("ob");
        if let Some(ob) = entry.target_of("ob", "Object")
            && ob.int("restrictflag") & OB_HIDE_VIEWPORT == 0
            && seen.insert(address)
            && seen.len() <= MAX_OBJECTS
        {
            out.push(ob);
        }
    }
    for child in collection.list("children") {
        if let Some(c) = child.target("collection") {
            collect_plain(&c, out, seen, visited, work, depth + 1);
        }
    }
}

/// Every object of a collection and the collections inside it.
fn collection_objects<'f, 'a>(
    collection: &Rec<'f, 'a>,
    out: &mut Vec<Rec<'f, 'a>>,
    seen: &mut HashSet<u64>,
    visited: &mut HashSet<usize>,
    steps: &mut usize,
    budget: usize,
    depth: usize,
) {
    if depth > MAX_DEPTH || *steps > budget || !visited.insert(collection.data.as_ptr() as usize) {
        return;
    }
    let entries = collection.list("gobject");
    // Every entry looked at is a step of the visit budget, a collection shared by many parents
    // included.
    *steps += entries.len() + 1;
    for entry in entries {
        let address = entry.ptr("ob");
        if let Some(ob) = entry.target_of("ob", "Object")
            && ob.int("restrictflag") & OB_HIDE_VIEWPORT == 0
            && seen.insert(address)
            && seen.len() <= MAX_OBJECTS
        {
            out.push(ob);
        }
    }
    let children = collection.list("children");
    *steps += children.len();
    for child in children {
        if let Some(c) = child.target("collection") {
            collection_objects(&c, out, seen, visited, steps, budget, depth + 1);
        }
    }
}

struct Walker<'f, 'a> {
    out: Collected<'f, 'a>,
    /// Objects already counted as missing something.
    noted: HashSet<usize>,
    /// Objects and collections visited so far, against `budget`.
    visits: usize,
    budget: usize,
    /// The objects of each collection shown as an instance, with their matrices, found once.
    shown: HashMap<usize, Rc<Vec<(Rec<'f, 'a>, Mat4)>>>,
}

impl<'f, 'a> Walker<'f, 'a> {
    /// Takes one object at its matrix: a mesh is placed, an empty may show a collection, other
    /// kinds that need Blender are counted.
    fn object(&mut self, ob: &Rec<'f, 'a>, matrix: Mat4, depth: usize) {
        if !self.visit() {
            return;
        }
        // The start of the object's block tells it from every other object.
        let address = ob.data.as_ptr() as usize;
        let ty = ob.int("type");
        if ty == OB_MESH {
            self.modifiers(ob, address);
            if self.out.placed.len() < MAX_PLACED {
                self.out.placed.push(Placed {
                    object: *ob,
                    matrix,
                });
            } else {
                self.out.skipped += 1;
            }
        } else if ty == OB_EMPTY {
            self.instance(ob, matrix, depth);
        } else if let Some(name) = kind_name(ty)
            && self.noted.insert(address)
        {
            self.out.missing.objects += 1;
            self.out.missing.note(name.to_owned());
        }
    }

    /// Counts a visit; false (and the object counted as left out) once the budget is spent.
    fn visit(&mut self) -> bool {
        self.visits += 1;
        if self.visits > self.budget {
            self.out.skipped += 1;
            return false;
        }
        true
    }

    /// The modifiers of a mesh object that work in the viewport and change its shape.
    fn modifiers(&mut self, ob: &Rec<'f, 'a>, address: usize) {
        let mut any = false;
        for modifier in ob.list("modifiers") {
            let name = modifier.type_name();
            let base = modifier.sub("modifier");
            let enabled = base
                .as_ref()
                .is_none_or(|m| m.int("mode") & MODIFIER_REALTIME != 0);
            if enabled && !is_shape_neutral(name) {
                any = true;
                if let Some(name) = modifier_name(name) {
                    self.out.missing.note(name);
                }
            }
        }
        if any && self.noted.insert(address) {
            self.out.missing.objects += 1;
        }
    }

    /// An empty that shows a collection puts its objects where the empty is.
    fn instance(&mut self, empty: &Rec<'f, 'a>, matrix: Mat4, depth: usize) {
        if depth >= MAX_DEPTH / 4 || empty.int("transflag") & OB_DUPLICOLLECTION == 0 {
            return;
        }
        let Some(collection) = empty.target("dup_group") else {
            return;
        };
        let offset = collection.f32s::<3>("dupli_ofs").unwrap_or([0.0; 3]);
        let mut shift = IDENTITY;
        shift[12] = -offset[0];
        shift[13] = -offset[1];
        shift[14] = -offset[2];
        let base = multiply(&matrix, &shift);
        if !self.visit() {
            return;
        }
        let key = collection.data.as_ptr() as usize;
        let objects = match self.shown.get(&key) {
            Some(known) => Rc::clone(known),
            None => {
                let mut found = Vec::new();
                let mut steps = 0;
                collection_objects(
                    &collection,
                    &mut found,
                    &mut HashSet::new(),
                    &mut HashSet::new(),
                    &mut steps,
                    self.budget,
                    0,
                );
                self.visits += steps;
                if self.visits > self.budget {
                    self.out.skipped += 1;
                    return;
                }
                let made: Rc<Vec<_>> = Rc::new(
                    found
                        .into_iter()
                        .map(|ob| {
                            let m = world_matrix(&ob, 0);
                            (ob, m)
                        })
                        .collect(),
                );
                self.shown.insert(key, Rc::clone(&made));
                made
            }
        };
        for (ob, world) in objects.iter() {
            if self.visits > self.budget {
                self.out.skipped += 1;
                break;
            }
            let m = multiply(&base, world);
            self.object(ob, m, depth + 1);
        }
    }
}

/// The visible objects of the active scene and what cannot be shown.
pub(crate) fn collect<'f, 'a>(file: &'f File<'a>) -> Collected<'f, 'a> {
    collect_within(file, MAX_VISITS)
}

/// [`collect`] with a given budget of visits.
pub(crate) fn collect_within<'f, 'a>(file: &'f File<'a>, budget: usize) -> Collected<'f, 'a> {
    let mut walker = Walker {
        out: Collected {
            placed: Vec::new(),
            missing: Missing::default(),
            skipped: 0,
            visits: 0,
            scene_work: 0,
        },
        noted: HashSet::new(),
        visits: 0,
        budget,
        shown: HashMap::new(),
    };
    let Some(scene) = active_scene(file) else {
        return walker.out;
    };
    let mut work = 0;
    let objects = scene_objects(file, &scene, &mut work);
    walker.out.scene_work = work;
    for ob in objects {
        if walker.out.placed.len() >= MAX_PLACED || walker.visits > budget {
            walker.out.skipped += 1;
            break;
        }
        let matrix = world_matrix(&ob, 0);
        walker.object(&ob, matrix, 0);
    }
    walker.out.visits = walker.visits;
    walker.out
}
