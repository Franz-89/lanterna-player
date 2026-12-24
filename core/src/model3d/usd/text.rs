//! The text layer format (`.usda`, and `.usd` files that start with `#usda`): prims, properties,
//! metadata and variant sets, read into the same tree of nodes a binary layer has. Number arrays
//! are parsed straight into their vectors; values the reader has no use for are skipped without
//! being built. Nesting is limited, and every read stops at the end of the bytes.

use std::collections::HashMap;

use super::layer::{Kind, Layer, ListOp, NONE, Names, Node, Store, Value, spec};
use crate::model3d::error::ModelError;
use crate::model3d::scan::line_of;

/// Prims and variant bodies nested deeper than this are refused.
const MAX_DEPTH: usize = 128;
/// Most nodes (prims and properties) a text layer may have.
const MAX_NODES: usize = 1 << 22;

pub(super) struct Parser<'a> {
    pub(super) b: &'a [u8],
    pub(super) i: usize,
    /// The value being read is a matrix: its numbers come in rows.
    pub(super) matrix: bool,
    names: Names,
    nodes: Vec<Node>,
    fields: Vec<Vec<(String, Value)>>,
    by_key: HashMap<(u32, Kind, String), u32>,
}

type Parsed<T> = Option<T>;

impl<'a> Parser<'a> {
    fn new(b: &'a [u8]) -> Self {
        let root = Node {
            parent: NONE,
            name: 0,
            kind: Kind::Root,
            spec: spec::ROOT,
            first_child: NONE,
            next: NONE,
            fields: NONE,
        };
        let mut names = Names::default();
        names.push("");
        Self {
            b,
            i: 0,
            matrix: false,
            names,
            nodes: vec![root],
            fields: Vec::new(),
            by_key: HashMap::new(),
        }
    }

    /// Skips whitespace and `#` comments.
    pub(super) fn ws(&mut self) {
        loop {
            while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.b.get(self.i) == Some(&b'#') {
                while self.b.get(self.i).is_some_and(|&c| c != b'\n') {
                    self.i += 1;
                }
            } else {
                return;
            }
        }
    }

    pub(super) fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    pub(super) fn expect(&mut self, c: u8) -> Parsed<()> {
        self.eat(c).then_some(())
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.i).copied()
    }

    fn node(&mut self, parent: u32, kind: Kind, name: &str, spec: u8) -> u32 {
        let key = (parent, kind, name.to_string());
        if let Some(&id) = self.by_key.get(&key) {
            return id;
        }
        let id = self.nodes.len() as u32;
        let token = self.names.push(name);
        self.nodes.push(Node {
            parent,
            name: token,
            kind,
            spec,
            first_child: NONE,
            next: NONE,
            fields: NONE,
        });
        self.by_key.insert(key, id);
        id
    }

    fn fields_of(&mut self, node: u32) -> &mut Vec<(String, Value)> {
        let n = &mut self.nodes[node as usize];
        if n.fields == NONE {
            n.fields = self.fields.len() as u32;
            self.fields.push(Vec::new());
        }
        &mut self.fields[n.fields as usize]
    }

    fn set(&mut self, node: u32, name: &str, value: Value) {
        let f = self.fields_of(node);
        match f.iter_mut().find(|(k, _)| k == name) {
            Some(slot) => slot.1 = value,
            None => f.push((name.to_string(), value)),
        }
    }

    fn has(&mut self, node: u32, name: &str) -> bool {
        self.fields_of(node).iter().any(|(k, _)| k == name)
    }

    /// Merges a list edit into the list the node already has under `name`.
    fn set_items(&mut self, node: u32, name: &str, keyword: &str, items: Vec<String>) {
        let f = self.fields_of(node);
        if let Some((_, Value::Items(op))) = f.iter_mut().find(|(k, _)| k == name) {
            Self::merge_op(op, keyword, items);
            return;
        }
        let mut op = ListOp::default();
        Self::merge_op(&mut op, keyword, items);
        self.set(node, name, Value::Items(op));
    }

    fn set_refs(
        &mut self,
        node: u32,
        name: &str,
        keyword: &str,
        items: Vec<super::layer::Reference>,
    ) {
        let f = self.fields_of(node);
        if let Some((_, Value::Refs(op))) = f.iter_mut().find(|(k, _)| k == name) {
            Self::merge_op(op, keyword, items);
            return;
        }
        let mut op = ListOp::default();
        Self::merge_op(&mut op, keyword, items);
        self.set(node, name, Value::Refs(op));
    }

    /// `( key = value ... )` after a prim, a property or at the top of the file.
    fn metadata(&mut self, node: u32) -> Parsed<()> {
        self.expect(b'(')?;
        loop {
            self.ws();
            if self.eat(b')') {
                return Some(());
            }
            if self.eat(b';') {
                continue;
            }
            if matches!(self.peek()?, b'"' | b'\'') {
                self.string()?;
                continue;
            }
            let mut key = self.word().to_string();
            let mut keyword = String::new();
            if matches!(
                key.as_str(),
                "prepend" | "append" | "add" | "delete" | "reorder"
            ) {
                keyword = std::mem::take(&mut key);
                key = self.word().to_string();
            }
            if key.is_empty() {
                return None;
            }
            self.expect(b'=')?;
            if keyword == "reorder" {
                self.skip_value()?;
                continue;
            }
            match key.as_str() {
                "references" | "payload" => {
                    let items = self.reference_list()?;
                    self.set_refs(node, &key, &keyword, items);
                }
                "inherits" | "specializes" | "variantSets" | "apiSchemas" => {
                    let field = match key.as_str() {
                        "inherits" => "inheritPaths",
                        "variantSets" => "variantSetNames",
                        other => other,
                    };
                    let items = self.text_list()?;
                    self.set_items(node, field, &keyword, items);
                }
                "variants" => {
                    self.expect(b'{')?;
                    let mut chosen = Vec::new();
                    while !self.eat(b'}') {
                        self.word();
                        let set = self.word().to_string();
                        self.expect(b'=')?;
                        chosen.push((set, self.string()?));
                    }
                    self.set(node, "variantSelection", Value::Sel(chosen));
                }
                "kind" | "defaultPrim" | "upAxis" | "interpolation" | "bindMaterialAs" => {
                    let v = self.text()?;
                    self.set(node, &key, Value::S(v));
                }
                "active" | "instanceable" | "hidden" => {
                    let v = self.word().to_string();
                    self.set(node, &key, Value::Bool(v == "true" || v == "1"));
                }
                "metersPerUnit" | "elementSize" => {
                    let v = self.number()?;
                    self.set(node, &key, Value::F(vec![v]));
                }
                "subLayers" => {
                    let items = self.reference_list()?;
                    let assets = items.into_iter().map(|r| r.asset).collect();
                    self.set(node, &key, Value::Ss(assets));
                }
                _ => self.skip_value()?,
            }
        }
    }

    fn prim(&mut self, parent: u32, specifier: &str, depth: usize) -> Parsed<()> {
        if depth > MAX_DEPTH || self.nodes.len() > MAX_NODES {
            return None;
        }
        let type_name = if matches!(self.peek()?, b'"' | b'\'') {
            String::new()
        } else {
            self.word().to_string()
        };
        let name = self.string()?;
        let node = self.node(parent, Kind::Prim, &name, spec::PRIM);
        let value = match specifier {
            "def" => 0,
            "over" => 1,
            _ => 2,
        };
        // A `def` in any place makes the prim defined; `over`s do not undo it.
        if !self.has(node, "specifier") || value == 0 {
            self.set(node, "specifier", Value::Int(value));
        }
        if !type_name.is_empty() {
            self.set(node, "typeName", Value::S(type_name));
        }
        if self.peek()? == b'(' {
            self.metadata(node)?;
        }
        self.expect(b'{')?;
        self.body(node, depth)
    }

    fn body(&mut self, node: u32, depth: usize) -> Parsed<()> {
        loop {
            self.ws();
            if self.eat(b'}') {
                return Some(());
            }
            if self.eat(b';') {
                continue;
            }
            let word = self.word().to_string();
            match word.as_str() {
                "def" | "over" | "class" => self.prim(node, &word, depth + 1)?,
                "variantSet" => self.variant_set(node, depth)?,
                "reorder" => {
                    self.word();
                    self.expect(b'=')?;
                    self.skip_value()?;
                }
                "" => return None,
                _ => self.property(node, word)?,
            }
        }
    }

    fn variant_set(&mut self, prim: u32, depth: usize) -> Parsed<()> {
        if depth + 1 > MAX_DEPTH {
            return None;
        }
        let set = self.string()?;
        self.expect(b'=')?;
        self.expect(b'{')?;
        self.node(prim, Kind::Variant, &format!("{{{set}=}}"), 11);
        let known = matches!(
            self.fields_of(prim).iter().find(|(k, _)| k == "variantSetNames"),
            Some((_, Value::Items(op))) if op.explicit.as_ref().is_some_and(|e| e.contains(&set))
                || op.prepend.contains(&set) || op.append.contains(&set) || op.add.contains(&set)
        );
        if !known {
            self.set_items(prim, "variantSetNames", "append", vec![set.clone()]);
        }
        while !self.eat(b'}') {
            let name = self.string()?;
            let body = self.node(
                prim,
                Kind::Variant,
                &format!("{{{set}={name}}}"),
                spec::VARIANT,
            );
            if self.peek()? == b'(' {
                self.metadata(body)?;
            }
            self.expect(b'{')?;
            self.body(body, depth + 1)?;
        }
        Some(())
    }

    fn property(&mut self, node: u32, first: String) -> Parsed<()> {
        let mut word = first;
        let mut keyword = String::new();
        if matches!(word.as_str(), "prepend" | "append" | "add" | "delete") {
            keyword = std::mem::take(&mut word);
            word = self.word().to_string();
        }
        let mut variability = "";
        loop {
            match word.as_str() {
                "custom" => {}
                "uniform" => variability = "uniform",
                "config" => {}
                _ => break,
            }
            word = self.word().to_string();
        }
        if word == "rel" {
            let name = self.word().to_string();
            let prop = self.node(node, Kind::Prop, &name, spec::RELATIONSHIP);
            if self.eat(b'=') {
                let targets = self.text_list()?;
                self.set_items(prop, "targetPaths", &keyword, targets);
            }
            if self.peek() == Some(b'(') {
                self.metadata(prop)?;
            }
            return Some(());
        }
        // An attribute: `type name`, `type name = value`, `type name.timeSamples = {...}`.
        let mut type_name = word;
        if self.b[self.i..].starts_with(b"[]") {
            self.i += 2;
            type_name.push_str("[]");
        }
        let full = self.word().to_string();
        let (name, suffix) = match full.split_once('.') {
            Some((n, s)) => (n.to_string(), s.to_string()),
            None => (full, String::new()),
        };
        if name.is_empty() {
            return None;
        }
        let prop = self.node(node, Kind::Prop, &name, spec::ATTRIBUTE);
        self.set(prop, "typeName", Value::S(type_name.clone()));
        if !variability.is_empty() {
            self.set(prop, "variability", Value::S(variability.into()));
        }
        if self.eat(b'=') {
            match suffix.as_str() {
                "" | "default" => {
                    let v = self.typed(&type_name)?;
                    self.set(prop, "default", v);
                }
                "connect" => {
                    let targets = self.text_list()?;
                    self.set_items(prop, "connectionPaths", &keyword, targets);
                }
                "timeSamples" => {
                    if let Some(v) = self.first_sample(&type_name)? {
                        self.set(prop, "timeSamples", v);
                    }
                }
                _ => self.skip_value()?,
            }
        }
        if self.peek() == Some(b'(') {
            self.metadata(prop)?;
        }
        Some(())
    }

    /// `{ time: value, ... }`: the value at the earliest time.
    fn first_sample(&mut self, type_name: &str) -> Parsed<Option<Value>> {
        self.expect(b'{')?;
        let mut best: Option<(f64, Value)> = None;
        while !self.eat(b'}') {
            let time = self.number()?;
            self.expect(b':')?;
            if best.as_ref().is_none_or(|(t, _)| time < *t) {
                let v = self.typed(type_name)?;
                best = Some((time, v));
            } else {
                self.skip_value()?;
            }
            self.eat(b',');
        }
        Some(best.map(|(_, v)| v))
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Layer, ModelError> {
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if !text.starts_with(b"#usda") {
        return Err(ModelError::malformed("the USD text has no #usda header"));
    }
    let mut p = Parser::new(text);
    let ok = (|| -> Parsed<()> {
        if p.peek() == Some(b'(') {
            p.metadata(0)?;
        }
        loop {
            p.ws();
            if p.i >= p.b.len() {
                return Some(());
            }
            let word = p.word().to_string();
            match word.as_str() {
                "def" | "over" | "class" => p.prim(0, &word, 0)?,
                "reorder" => {
                    p.word();
                    p.expect(b'=')?;
                    p.skip_value()?;
                }
                _ => return None,
            }
        }
    })();
    if ok.is_none() {
        return Err(ModelError::malformed(format!(
            "the USD text is damaged at line {}",
            line_of(text, p.i)
        )));
    }
    Ok(Layer::new(p.names, p.nodes, Store::Text(p.fields), 0))
}
