//! Composition: the layers of a scene and the prims they make together. A prim is the list of its
//! sources (a node in a layer each), strongest first: what the prim says itself, then its
//! inherited classes, the chosen variants, what it references or takes as payload, and last what
//! it specializes. Children come from the sources of the parent, so a prim in a referenced layer
//! shows up below the prim that references it. Only layers inside the package (or beside a loose
//! file) are followed; the arcs and the prims they make are counted and bounded.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::assets::{Assets, Place};
use super::crate_file;
use super::layer::{Kind, Layer, ListOp, NONE, Reference, Value};
use super::text;
use crate::model3d::error::ModelError;

const MAX_LAYERS: usize = 512;
const MAX_STACK: usize = 256;
const MAX_PRIMS: usize = 1 << 20;
const MAX_ARC_DEPTH: usize = 24;
const MAX_SOURCES: usize = 4096;
const MAX_SUBLAYER_DEPTH: usize = 8;

/// One place a prim is described: a prim or variant body of a layer, and how paths written in
/// that layer map to the scene (`NONE`: the same).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Source {
    pub layer: u32,
    pub node: u32,
    pub map: u32,
}

/// A reference's way of turning the paths of the referenced layer into the paths of the layer that
/// references it: the target prim's path becomes the referencing prim's.
struct Map {
    from: String,
    to: String,
    parent: u32,
}

pub(super) struct LayerEntry {
    pub layer: Layer,
    pub place: Place,
    /// The layer and its sublayers, strongest first.
    pub stack: Vec<u32>,
}

pub(super) struct Prim {
    pub name: String,
    pub path: String,
    pub parent: u32,
    pub sources: Vec<Source>,
    children: Option<Vec<u32>>,
}

/// An attribute's winning value, and where it came from.
pub(super) struct Attr {
    pub value: Value,
    pub layer: u32,
    pub node: u32,
}

/// What was left out, for the warnings.
#[derive(Default)]
pub(super) struct Notes {
    pub missing: Vec<PathBuf>,
    pub unreadable: usize,
    pub unresolved: usize,
    pub over_budget: bool,
}

pub(super) struct Stage<'a> {
    pub assets: Assets<'a>,
    pub layers: Vec<LayerEntry>,
    by_place: HashMap<Place, Option<u32>>,
    maps: Vec<Map>,
    pub prims: Vec<Prim>,
    by_path: HashMap<String, u32>,
    composing: HashSet<String>,
    pub notes: Notes,
    /// The bytes of all layers read.
    pub layer_bytes: usize,
}

struct Expand {
    out: Vec<Source>,
    seen: HashSet<(u32, u32)>,
    selection: HashMap<String, String>,
    specializes: Vec<(Source, Vec<String>)>,
}

fn parse_layer(bytes: Vec<u8>) -> Result<Layer, ModelError> {
    if bytes.starts_with(crate_file::MAGIC) {
        crate_file::parse(bytes)
    } else {
        text::parse(&bytes)
    }
}

/// The rest of `path` after `prefix` when `prefix` is a whole number of its parts.
fn strip_prefix<'p>(path: &'p str, prefix: &str) -> Option<&'p str> {
    let rest = path.strip_prefix(prefix)?;
    (prefix == "/" || rest.is_empty() || rest.starts_with(['/', '.'])).then_some(rest)
}

impl<'a> Stage<'a> {
    /// Opens the scene whose root layer is `bytes`, found at `place`.
    pub fn open(assets: Assets<'a>, bytes: Vec<u8>, place: Place) -> Result<Self, ModelError> {
        let mut stage = Self {
            assets,
            layers: Vec::new(),
            by_place: HashMap::new(),
            maps: Vec::new(),
            prims: Vec::new(),
            by_path: HashMap::new(),
            composing: HashSet::new(),
            notes: Notes::default(),
            layer_bytes: bytes.len(),
        };
        let root = parse_layer(bytes)?;
        let root = stage.add_layer(root, place, 0);
        let sources = stage.layers[root as usize]
            .stack
            .iter()
            .map(|&l| Source {
                layer: l,
                node: stage.layers[l as usize].layer.root,
                map: NONE,
            })
            .collect();
        stage.prims.push(Prim {
            name: String::new(),
            path: "/".into(),
            parent: NONE,
            sources,
            children: None,
        });
        stage.by_path.insert("/".into(), 0);
        Ok(stage)
    }

    pub fn root_layer(&self) -> &Layer {
        &self.layers[0].layer
    }

    /// Adds a layer and loads its sublayers; returns its index.
    fn add_layer(&mut self, layer: Layer, place: Place, depth: usize) -> u32 {
        let index = self.layers.len() as u32;
        let subs = match layer.field(layer.root, "subLayers") {
            Some(Value::Ss(s)) => s,
            _ => Vec::new(),
        };
        self.layers.push(LayerEntry {
            layer,
            place: place.clone(),
            stack: vec![index],
        });
        self.by_place.insert(place.clone(), Some(index));
        if depth < MAX_SUBLAYER_DEPTH {
            let mut stack = vec![index];
            for name in subs {
                if let Some(sub) = self.load(&place, &name, depth + 1) {
                    for l in self.layers[sub as usize].stack.clone() {
                        if !stack.contains(&l) && stack.len() < MAX_STACK {
                            stack.push(l);
                        }
                    }
                }
            }
            self.layers[index as usize].stack = stack;
        }
        index
    }

    /// The layer a name written in the layer at `from` refers to, loading it the first time.
    fn load(&mut self, from: &Place, name: &str, depth: usize) -> Option<u32> {
        let Some(place) = self.assets.resolve(from, name) else {
            self.notes.missing.push(PathBuf::from(name));
            return None;
        };
        if let Some(&known) = self.by_place.get(&place) {
            return known;
        }
        if self.layers.len() >= MAX_LAYERS {
            self.notes.over_budget = true;
            return None;
        }
        let bytes = self.assets.read_layer(&place);
        self.layer_bytes += bytes.as_ref().map_or(0, Vec::len);
        let parsed = bytes.ok_or(()).and_then(|b| parse_layer(b).map_err(|_| ()));
        match parsed {
            Ok(layer) => Some(self.add_layer(layer, place, depth)),
            Err(()) => {
                self.notes.unreadable += 1;
                self.by_place.insert(place, None);
                None
            }
        }
    }

    pub fn layer(&self, index: u32) -> &Layer {
        &self.layers[index as usize].layer
    }

    pub fn place(&self, index: u32) -> &Place {
        &self.layers[index as usize].place
    }

    fn translate(&self, mut map: u32, path: &str) -> Option<String> {
        let mut p = path.to_string();
        while map != NONE {
            let m = &self.maps[map as usize];
            let rest = strip_prefix(&p, &m.from)?;
            p = format!("{}{rest}", m.to);
            map = m.parent;
        }
        Some(p)
    }

    /// The scene path of a path written in the layer of `source`.
    pub fn scene_path(&self, source: &Source, path: &str) -> Option<String> {
        self.translate(source.map, path)
    }

    // -- composition --------------------------------------------------------------------------

    fn expand_all(&mut self, local: Vec<Source>) -> Vec<Source> {
        let mut x = Expand {
            out: Vec::new(),
            seen: HashSet::new(),
            selection: HashMap::new(),
            specializes: Vec::new(),
        };
        for s in &local {
            if let Some(Value::Sel(v)) = self.layer(s.layer).field(s.node, "variantSelection") {
                for (set, name) in v {
                    x.selection.entry(set).or_insert(name);
                }
            }
        }
        for s in local {
            self.expand(s, &mut x, 0);
        }
        for (s, paths) in std::mem::take(&mut x.specializes) {
            for p in paths {
                self.add_class(&s, &p, &mut x);
            }
        }
        x.out
    }

    /// The sources of the prim at `path` (written in the layer of `s`), added after `s`.
    fn add_class(&mut self, s: &Source, path: &str, x: &mut Expand) {
        let Some(path) = self.translate(s.map, path) else {
            self.notes.unresolved += 1;
            return;
        };
        match self.prim_at(&path) {
            Some(t) => {
                for c in self.prims[t as usize].sources.clone() {
                    if x.seen.insert((c.layer, c.node)) && x.out.len() < MAX_SOURCES {
                        x.out.push(c);
                    }
                }
            }
            None => self.notes.unresolved += 1,
        }
    }

    fn expand(&mut self, s: Source, x: &mut Expand, depth: usize) {
        if depth > MAX_ARC_DEPTH || x.out.len() >= MAX_SOURCES || !x.seen.insert((s.layer, s.node))
        {
            return;
        }
        x.out.push(s);
        let l = self.layer(s.layer);
        let field = |name: &str| l.field(s.node, name);
        let (inherits, sets, refs, payload, special) = (
            field("inheritPaths"),
            field("variantSetNames"),
            field("references"),
            field("payload"),
            field("specializes"),
        );
        if let Some(Value::Sel(v)) = field("variantSelection") {
            for (set, name) in v {
                x.selection.entry(set).or_insert(name);
            }
        }
        let items = |v: Option<Value>| -> Vec<String> {
            let mut list = Vec::new();
            if let Some(Value::Items(op)) = v {
                op.apply(&mut list);
            }
            list
        };
        for p in items(inherits) {
            self.add_class(&s, &p, x);
        }
        for set in items(sets) {
            let l = self.layer(s.layer);
            let name = match x.selection.get(&set) {
                Some(n) => Some(n.clone()),
                None => l.variant_names(s.node, &set).into_iter().next(),
            };
            let body = name.and_then(|n| l.variant(s.node, &set, &n));
            if let Some(body) = body {
                self.expand(Source { node: body, ..s }, x, depth + 1);
            }
        }
        for op in [refs, payload] {
            let mut list: Vec<Reference> = Vec::new();
            if let Some(Value::Refs(op)) = op {
                op.apply(&mut list);
            }
            for r in list {
                self.follow(&s, &r, x, depth);
            }
        }
        let paths = items(special);
        if !paths.is_empty() {
            x.specializes.push((s, paths));
        }
    }

    /// Adds the sources of the prim a reference or payload names.
    fn follow(&mut self, s: &Source, r: &Reference, x: &mut Expand, depth: usize) {
        let target = if r.asset.is_empty() {
            Some(s.layer)
        } else {
            let from = self.place(s.layer).clone();
            self.load(&from, &r.asset, 0)
        };
        let Some(target) = target else {
            self.notes.unresolved += 1;
            return;
        };
        let root = self.layers[target as usize].stack[0];
        let path = if r.prim.is_empty() || r.prim == "/" {
            let l = self.layer(root);
            match l.field(l.root, "defaultPrim") {
                Some(Value::S(name)) if !name.is_empty() => format!("/{name}"),
                _ => {
                    // Without a default prim the first prim stands in.
                    l.children(l.root)
                        .find(|&c| l.node(c).kind == Kind::Prim)
                        .map(|c| l.path(c))
                        .unwrap_or_default()
                }
            }
        } else {
            r.prim.clone()
        };
        if path.is_empty() {
            self.notes.unresolved += 1;
            return;
        }
        let to = self.layer(s.layer).path(s.node);
        self.maps.push(Map {
            from: path.clone(),
            to,
            parent: s.map,
        });
        let map = self.maps.len() as u32 - 1;
        let mut found = false;
        for l in self.layers[target as usize].stack.clone() {
            if let Some(node) = self.layer(l).find_prim(&path) {
                found = true;
                self.expand(
                    Source {
                        layer: l,
                        node,
                        map,
                    },
                    x,
                    depth + 1,
                );
            }
        }
        if !found {
            self.notes.unresolved += 1;
        }
    }

    /// The child of `parent` called `name`, composed the first time.
    fn child(&mut self, parent: u32, name: &str) -> Option<u32> {
        let path = if parent == 0 {
            format!("/{name}")
        } else {
            format!("{}/{name}", self.prims[parent as usize].path)
        };
        if let Some(&id) = self.by_path.get(&path) {
            return Some(id);
        }
        if self.prims.len() >= MAX_PRIMS {
            self.notes.over_budget = true;
            return None;
        }
        if !self.composing.insert(path.clone()) {
            return None;
        }
        let mut local = Vec::new();
        for s in &self.prims[parent as usize].sources {
            let l = &self.layers[s.layer as usize].layer;
            if let Some(node) = l.find(s.node, Kind::Prim, name) {
                local.push(Source { node, ..*s });
            }
        }
        let sources = self.expand_all(local);
        self.composing.remove(&path);
        if sources.is_empty() {
            return None;
        }
        let id = self.prims.len() as u32;
        self.prims.push(Prim {
            name: name.to_string(),
            path: path.clone(),
            parent,
            sources,
            children: None,
        });
        self.by_path.insert(path, id);
        Some(id)
    }

    /// The prims below `prim`, composed the first time.
    pub fn children(&mut self, prim: u32) -> Vec<u32> {
        if let Some(c) = &self.prims[prim as usize].children {
            return c.clone();
        }
        let mut names: Vec<String> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut order: Vec<(u32, u32)> = Vec::new();
        for s in &self.prims[prim as usize].sources {
            let l = &self.layers[s.layer as usize].layer;
            for c in l.children(s.node) {
                if l.node(c).kind == Kind::Prim && seen.insert(l.name(c)) {
                    order.push((s.layer, c));
                }
            }
        }
        for (layer, c) in order {
            names.push(self.layers[layer as usize].layer.name(c).to_string());
        }
        let out: Vec<u32> = names.iter().filter_map(|n| self.child(prim, n)).collect();
        self.prims[prim as usize].children = Some(out.clone());
        out
    }

    /// The prim at a scene path like `/A/B`.
    pub fn prim_at(&mut self, path: &str) -> Option<u32> {
        if path.contains('.') {
            return None;
        }
        let mut at = 0u32;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            at = self.child(at, part)?;
        }
        Some(at)
    }

    // -- values -------------------------------------------------------------------------------

    /// A field of the prim itself: the first source that has it.
    pub fn prim_field(&self, prim: u32, name: &str) -> Option<Value> {
        self.prims[prim as usize]
            .sources
            .iter()
            .find_map(|s| self.layer(s.layer).field(s.node, name))
    }

    pub fn type_name(&self, prim: u32) -> String {
        match self.prim_field(prim, "typeName") {
            Some(Value::S(s)) => s,
            _ => String::new(),
        }
    }

    /// True when some source says `def` (the prim is not only an `over` or a `class`).
    pub fn is_defined(&self, prim: u32) -> bool {
        self.prims[prim as usize].sources.iter().any(|s| {
            matches!(
                self.layer(s.layer).field(s.node, "specifier"),
                Some(Value::Int(0))
            )
        })
    }

    /// The value of an attribute without a time: the strongest source that has a value. A value
    /// block ends the search with nothing.
    pub fn attr(&self, prim: u32, name: &str) -> Option<Attr> {
        for s in &self.prims[prim as usize].sources {
            let l = self.layer(s.layer);
            let Some(node) = l.find(s.node, Kind::Prop, name) else {
                continue;
            };
            match l.value(node) {
                Some(Value::Block) => return None,
                Some(value) => {
                    return Some(Attr {
                        value,
                        layer: s.layer,
                        node,
                    });
                }
                None => {}
            }
        }
        None
    }

    /// Metadata of the attribute the value came from (`interpolation`, `elementSize`).
    pub fn meta(&self, attr: &Attr, key: &str) -> Option<Value> {
        self.layer(attr.layer).field(attr.node, key)
    }

    /// The node of a property of the prim with some opinion, strongest first.
    pub fn prop_nodes<'s>(
        &'s self,
        prim: u32,
        name: &'s str,
    ) -> impl Iterator<Item = (Source, u32)> + 's {
        self.prims[prim as usize]
            .sources
            .iter()
            .filter_map(move |s| {
                let n = self.layer(s.layer).find(s.node, Kind::Prop, name)?;
                Some((*s, n))
            })
    }

    /// The targets of a relationship (`field` = `targetPaths`) or the connections of an attribute
    /// (`connectionPaths`), as scene paths, weaker layers edited by stronger ones.
    pub fn path_list(&self, prim: u32, name: &str, field: &str) -> Vec<String> {
        let mut list: Vec<String> = Vec::new();
        for s in self.prims[prim as usize].sources.iter().rev() {
            let l = self.layer(s.layer);
            let Some(node) = l.find(s.node, Kind::Prop, name) else {
                continue;
            };
            if let Some(Value::Items(op)) = l.field(node, field) {
                let t = |v: &Vec<String>| -> Vec<String> {
                    v.iter().filter_map(|p| self.translate(s.map, p)).collect()
                };
                let mapped = ListOp {
                    explicit: op.explicit.as_ref().map(&t),
                    prepend: t(&op.prepend),
                    append: t(&op.append),
                    add: t(&op.add),
                    delete: t(&op.delete),
                };
                mapped.apply(&mut list);
            }
        }
        list
    }

    pub fn targets(&self, prim: u32, name: &str) -> Vec<String> {
        self.path_list(prim, name, "targetPaths")
    }

    /// True when the prim or an ancestor of the scene says `field` is false for `active`.
    pub fn active(&self, prim: u32) -> bool {
        !matches!(self.prim_field(prim, "active"), Some(Value::Bool(false)))
    }

    /// The layer where a prim's strongest source is, for resolving the files its values name.
    pub fn first_source(&self, prim: u32) -> Option<Source> {
        self.prims[prim as usize].sources.first().copied()
    }
}
