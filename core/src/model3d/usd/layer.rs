//! One USD layer in memory, whatever file it came from: a tree of specs (prims, properties and
//! variant bodies) with their fields. A binary layer keeps its bytes and decodes a value when it
//! is asked for; a text layer holds values parsed already.

use super::crate_file::{CrateData, Ctx};

/// "No node" in a link of the tree.
pub(super) const NONE: u32 = u32::MAX;

/// A value read from a layer. Numbers of any width are `f64` when scalar and `f32` in arrays (the
/// scene is `f32`); `dim` of an array is the number of floats per element (3 for `point3f`).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    /// The opinion "no value" (`None` in text, a value block in binary).
    Block,
    Bool(bool),
    Int(i64),
    /// A scalar or small vector of any float type, a quaternion as `w x y z`, a matrix by rows.
    F(Vec<f64>),
    /// An array of floats with `dim` floats per element.
    Fs(u8, Vec<f32>),
    Is(Vec<i32>),
    Ls(Vec<i64>),
    /// A token, a string, an asset path or a path.
    S(String),
    Ss(Vec<String>),
    /// A list of tokens, strings or paths with the way it combines with weaker lists.
    Items(ListOp<String>),
    /// References or payloads.
    Refs(ListOp<Reference>),
    /// Variant selections: set name and chosen variant.
    Sel(Vec<(String, String)>),
    /// A kind of value the reader has no use for.
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reference {
    /// The layer, empty for the layer that holds the reference.
    pub asset: String,
    /// The prim in that layer, empty for its default prim.
    pub prim: String,
}

/// A list that edits the list of a weaker layer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ListOp<T> {
    pub explicit: Option<Vec<T>>,
    pub prepend: Vec<T>,
    pub append: Vec<T>,
    pub add: Vec<T>,
    pub delete: Vec<T>,
}

impl<T> Default for ListOp<T> {
    fn default() -> Self {
        Self {
            explicit: None,
            prepend: Vec::new(),
            append: Vec::new(),
            add: Vec::new(),
            delete: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> ListOp<T> {
    /// A list that is just `items`.
    pub fn explicit(items: Vec<T>) -> Self {
        Self {
            explicit: Some(items),
            ..Self::default()
        }
    }

    /// Edits `list`, the result of the weaker layers.
    pub fn apply(&self, list: &mut Vec<T>) {
        if let Some(items) = &self.explicit {
            list.clone_from(items);
            return;
        }
        list.retain(|x| !self.delete.contains(x));
        for x in &self.add {
            if !list.contains(x) {
                list.push(x.clone());
            }
        }
        for x in &self.append {
            list.retain(|y| y != x);
            list.push(x.clone());
        }
        let mut front: Vec<T> = Vec::new();
        for x in &self.prepend {
            if !front.contains(x) {
                front.push(x.clone());
            }
        }
        list.retain(|y| !front.contains(y));
        front.append(list);
        *list = front;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Kind {
    Root,
    Prim,
    /// An attribute or a relationship.
    Prop,
    /// The body of a variant, `{set=name}`: it holds properties and prims like a prim.
    Variant,
}

/// Spec types of the binary format.
pub(super) mod spec {
    pub const ATTRIBUTE: u8 = 1;
    pub const PRIM: u8 = 6;
    pub const ROOT: u8 = 7;
    pub const RELATIONSHIP: u8 = 8;
    pub const VARIANT: u8 = 10;
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Node {
    pub parent: u32,
    /// Token of the name.
    pub name: u32,
    pub kind: Kind,
    /// The spec type of the binary format; 0 when the path has no spec of its own.
    pub spec: u8,
    pub first_child: u32,
    pub next: u32,
    /// Where the fields are: the start in the field sets (binary) or an index into the text
    /// fields; `NONE` for no fields.
    pub fields: u32,
}

/// The names of a layer: one string cut into tokens.
#[derive(Default)]
pub(super) struct Names {
    text: String,
    spans: Vec<(u32, u32)>,
}

impl Names {
    pub fn from_blob(blob: &[u8], count: usize) -> Self {
        let text = String::from_utf8_lossy(blob).into_owned();
        let mut spans = Vec::with_capacity(count.min(blob.len() / 2 + 1));
        let mut start = 0usize;
        for (i, &b) in text.as_bytes().iter().enumerate() {
            if b == 0 {
                if spans.len() < count {
                    spans.push((start as u32, (i - start) as u32));
                }
                start = i + 1;
            }
        }
        Self { text, spans }
    }

    pub fn push(&mut self, name: &str) -> u32 {
        let start = self.text.len() as u32;
        self.text.push_str(name);
        self.spans.push((start, name.len() as u32));
        self.spans.len() as u32 - 1
    }

    pub fn len(&self) -> usize {
        self.spans.len()
    }

    pub fn get(&self, id: u32) -> &str {
        self.spans
            .get(id as usize)
            .and_then(|&(s, l)| self.text.get(s as usize..(s + l) as usize))
            .unwrap_or("")
    }
}

pub(super) enum Store {
    Crate(Box<CrateData>),
    Text(Vec<Vec<(String, Value)>>),
}

pub(super) struct Layer {
    pub names: Names,
    nodes: Vec<Node>,
    table: Vec<u32>,
    pub store: Store,
    pub root: u32,
}

fn hash(parent: u32, kind: Kind, name: &str) -> usize {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ (u64::from(parent) << 8 | kind as u64);
    for &b in name.as_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    (h ^ (h >> 29)) as usize
}

impl Layer {
    /// Builds the layer around its nodes: links the children and indexes the names.
    pub fn new(names: Names, mut nodes: Vec<Node>, store: Store, root: u32) -> Self {
        for i in (0..nodes.len()).rev() {
            let parent = nodes[i].parent;
            if parent != NONE {
                nodes[i].next = nodes[parent as usize].first_child;
                nodes[parent as usize].first_child = i as u32;
            }
        }
        let size = (nodes.len() * 2).next_power_of_two().max(16);
        let mut table = vec![NONE; size];
        for (i, n) in nodes.iter().enumerate() {
            if n.parent == NONE {
                continue;
            }
            let mut slot = hash(n.parent, n.kind, names.get(n.name)) & (size - 1);
            while table[slot] != NONE {
                slot = (slot + 1) & (size - 1);
            }
            table[slot] = i as u32;
        }
        Self {
            names,
            nodes,
            table,
            store,
            root,
        }
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx { layer: self }
    }

    pub fn node(&self, id: u32) -> &Node {
        &self.nodes[id as usize]
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn name(&self, id: u32) -> &str {
        self.names.get(self.nodes[id as usize].name)
    }

    /// The child of `parent` with this kind and name.
    pub fn find(&self, parent: u32, kind: Kind, name: &str) -> Option<u32> {
        let mask = self.table.len() - 1;
        let mut slot = hash(parent, kind, name) & mask;
        loop {
            let id = self.table[slot];
            if id == NONE {
                return None;
            }
            let n = &self.nodes[id as usize];
            if n.parent == parent && n.kind == kind && self.names.get(n.name) == name {
                return Some(id);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn children(&self, id: u32) -> Children<'_> {
        Children {
            layer: self,
            at: self.nodes[id as usize].first_child,
        }
    }

    /// The prim at an absolute path like `/A/B` (variant bodies are not entered).
    pub fn find_prim(&self, path: &str) -> Option<u32> {
        let mut at = self.root;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            at = self.find(at, Kind::Prim, part)?;
        }
        Some(at)
    }

    /// The namespace path of a node, without variant bodies: `/A/B` or `/A/B.prop`.
    pub fn path(&self, id: u32) -> String {
        let mut parts: Vec<(&str, Kind)> = Vec::new();
        let mut at = id;
        while at != NONE && parts.len() < 4096 {
            let Some(n) = self.nodes.get(at as usize) else {
                break;
            };
            if matches!(n.kind, Kind::Prim | Kind::Prop) {
                parts.push((self.names.get(n.name), n.kind));
            }
            at = n.parent;
        }
        let mut out = String::new();
        for (name, kind) in parts.iter().rev() {
            out.push(if *kind == Kind::Prop { '.' } else { '/' });
            out.push_str(name);
        }
        if out.is_empty() {
            out.push('/');
        }
        out
    }

    /// The names a variant body is found by, `{set=name}`.
    pub fn variant(&self, prim: u32, set: &str, name: &str) -> Option<u32> {
        self.find(prim, Kind::Variant, &format!("{{{set}={name}}}"))
    }

    /// The names of the variants of a set: the variant bodies below the set's own body.
    pub fn variant_names(&self, prim: u32, set: &str) -> Vec<String> {
        let prefix = format!("{{{set}=");
        self.children(prim)
            .filter(|&c| self.nodes[c as usize].kind == Kind::Variant)
            .filter_map(|c| {
                let n = self.name(c);
                let rest = n.strip_prefix(&prefix)?.strip_suffix('}')?;
                (!rest.is_empty()).then(|| rest.to_string())
            })
            .collect()
    }

    pub fn has_spec(&self, id: u32) -> bool {
        self.nodes[id as usize].spec != 0
    }

    pub fn field(&self, id: u32, name: &str) -> Option<Value> {
        let n = &self.nodes[id as usize];
        if n.fields == NONE {
            return None;
        }
        match &self.store {
            Store::Crate(c) => c.field(n.fields, name, &self.ctx()),
            Store::Text(t) => t
                .get(n.fields as usize)?
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone()),
        }
    }

    pub fn has_field(&self, id: u32, name: &str) -> bool {
        let n = &self.nodes[id as usize];
        if n.fields == NONE {
            return false;
        }
        match &self.store {
            Store::Crate(c) => c.has_field(n.fields, name, &self.ctx()),
            Store::Text(t) => t
                .get(n.fields as usize)
                .is_some_and(|f| f.iter().any(|(k, _)| k == name)),
        }
    }

    /// The value of an attribute without a time: its default, else its first time sample.
    pub fn value(&self, id: u32) -> Option<Value> {
        let n = &self.nodes[id as usize];
        if n.fields == NONE {
            return None;
        }
        match &self.store {
            Store::Crate(c) => c.value(n.fields, &self.ctx()),
            Store::Text(t) => {
                let f = t.get(n.fields as usize)?;
                let find = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
                find("default").or_else(|| find("timeSamples"))
            }
        }
    }
}

pub(super) struct Children<'a> {
    layer: &'a Layer,
    at: u32,
}

impl Iterator for Children<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.at == NONE {
            return None;
        }
        let id = self.at;
        self.at = self.layer.nodes[id as usize].next;
        Some(id)
    }
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::S(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::F(v) if v.len() == 1 => Some(v[0]),
            Value::Int(i) => Some(*i as f64),
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Int(i) => Some(*i != 0),
            _ => None,
        }
    }

    /// A vector of `n` components.
    pub fn vec(&self, n: usize) -> Option<&[f64]> {
        match self {
            Value::F(v) if v.len() == n => Some(v),
            _ => None,
        }
    }

    pub fn vec3(&self) -> Option<[f64; 3]> {
        self.vec(3).map(|v| [v[0], v[1], v[2]])
    }

    /// The floats of an array whose elements have `dim` floats.
    pub fn floats(&self, dim: u8) -> Option<&[f32]> {
        match self {
            Value::Fs(d, v) if *d == dim => Some(v),
            _ => None,
        }
    }

    pub fn ints(&self) -> Option<&[i32]> {
        match self {
            Value::Is(v) => Some(v),
            _ => None,
        }
    }
}
