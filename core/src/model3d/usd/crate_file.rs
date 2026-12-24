//! The binary layer format (`.usdc`, and `.usd` files that start with `PXR-USDC`): a bootstrap, a
//! table of sections, and the sections that give tokens, strings, fields, field sets, the path
//! tree and the specs. Only the structure is read here; a value is decoded when it is asked for
//! (`crate_value.rs`). Versions 0.4 and later (all that compress their structure sections).

use std::sync::atomic::AtomicUsize;

use super::coding::{decompress, ints32};
use super::layer::{Kind, Layer, NONE, Names, Node, Store};
use crate::model3d::error::ModelError;

pub(super) const MAGIC: &[u8] = b"PXR-USDC";
/// The most nodes, tokens and fields a file may declare.
const MAX_ITEMS: usize = 1 << 24;
/// The most bytes a section may unpack to.
const MAX_UNPACKED: usize = 1 << 29;
/// Longest token, and the most bytes the names of all the paths may have.
const MAX_TOKEN: usize = 1 << 16;
const MAX_NAME: usize = 4096;
const MAX_PATH_BYTES: usize = 1 << 26;
/// Longest set of fields of one spec.
const MAX_SET: usize = 4096;
/// Bytes of arrays a layer decodes in all.
pub(super) const DECODE_BUDGET: usize = 1 << 31;

fn bad(what: &str) -> ModelError {
    ModelError::malformed(format!("the USD file is damaged: {what}"))
}

/// What a decoded layer keeps of the file.
pub(super) struct CrateData {
    pub(super) data: Vec<u8>,
    pub(super) minor: u8,
    /// Token of each string.
    pub(super) strings: Vec<u32>,
    pub(super) fields: Vec<(u32, u64)>,
    /// Field indices, a set after another, each ended by `NONE`.
    pub(super) fieldsets: Vec<u32>,
    /// Bytes of arrays this layer may still decode (a value is decoded each time it is asked for).
    pub(super) budget: AtomicUsize,
}

/// Where the names and the paths of the layer are, for the values that mention them.
pub(super) struct Ctx<'a> {
    pub layer: &'a Layer,
}

pub(super) fn u64_at(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        d.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

pub(super) fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The unpacked sections: a cursor over the bytes of one section.
struct Section<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Section<'a> {
    fn u64(&mut self) -> Result<u64, ModelError> {
        let v = u64_at(self.d, self.at).ok_or_else(|| bad("a section is cut off"))?;
        self.at += 8;
        Ok(v)
    }

    fn count(&mut self) -> Result<usize, ModelError> {
        let n = self.u64()?;
        usize::try_from(n)
            .ok()
            .filter(|&n| n <= MAX_ITEMS)
            .ok_or_else(|| bad("a section has too many items"))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ModelError> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| bad("a size overflows"))?;
        let out = self
            .d
            .get(self.at..end)
            .ok_or_else(|| bad("a section is cut off"))?;
        self.at = end;
        Ok(out)
    }

    /// `u64 size`, then that many bytes of coded integers: `n` of them.
    fn ints(&mut self, n: usize) -> Result<Vec<i32>, ModelError> {
        let size = self.count()?.min(MAX_UNPACKED);
        let packed = self.take(size)?;
        ints32(packed, n).ok_or_else(|| bad("coded integers do not unpack"))
    }
}

pub(super) fn parse(data: Vec<u8>) -> Result<Layer, ModelError> {
    if data.len() < 88 || !data.starts_with(MAGIC) {
        return Err(bad("no crate header"));
    }
    let (major, minor) = (data[8], data[9]);
    if major != 0 || minor < 4 {
        return Err(ModelError::Unsupported(format!(
            "USD crate version {major}.{minor}"
        )));
    }
    let toc = usize::try_from(u64_at(&data, 16).ok_or_else(|| bad("no table of contents"))?)
        .map_err(|_| bad("the table of contents is outside the file"))?;
    let sections = u64_at(&data, toc).ok_or_else(|| bad("no table of contents"))?;
    if sections > 64 {
        return Err(bad("too many sections"));
    }
    let find = |name: &str| -> Result<&[u8], ModelError> {
        for i in 0..sections as usize {
            let at = toc + 8 + i * 32;
            let head = data
                .get(at..at + 32)
                .ok_or_else(|| bad("the table is cut off"))?;
            let end = head[..16].iter().position(|&b| b == 0).unwrap_or(16);
            if &head[..end] == name.as_bytes() {
                let start = u64_at(head, 16).and_then(|v| usize::try_from(v).ok());
                let size = u64_at(head, 24).and_then(|v| usize::try_from(v).ok());
                return start
                    .zip(size)
                    .and_then(|(s, z)| data.get(s..s.checked_add(z)?))
                    .ok_or_else(|| bad("a section is outside the file"));
            }
        }
        Err(bad(&format!("no {name} section")))
    };

    // Tokens: a count, the size of their text, and that text compressed.
    let mut s = Section {
        d: find("TOKENS")?,
        at: 0,
    };
    let count = s.count()?;
    let unpacked = s.count()?;
    let packed = s.count()?;
    if unpacked > MAX_UNPACKED {
        return Err(bad("the tokens are too large"));
    }
    let blob = decompress(s.take(packed)?, unpacked)
        .filter(|b| b.len() == unpacked)
        .ok_or_else(|| bad("the tokens do not unpack"))?;
    if blob.split(|&b| b == 0).any(|t| t.len() > MAX_TOKEN) {
        return Err(bad("a token is too long"));
    }
    let names = Names::from_blob(&blob, count);
    if names.len() != count {
        return Err(bad("the token count is wrong"));
    }
    drop(blob);

    let mut s = Section {
        d: find("STRINGS")?,
        at: 0,
    };
    let count = s.count()?;
    let strings: Vec<u32> = s
        .take(
            count
                .checked_mul(4)
                .ok_or_else(|| bad("a size overflows"))?,
        )?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();

    let mut s = Section {
        d: find("FIELDS")?,
        at: 0,
    };
    let count = s.count()?;
    let tokens = s.ints(count)?;
    let size = s.count()?;
    let reps = decompress(s.take(size)?, count * 8)
        .filter(|b| b.len() == count * 8)
        .ok_or_else(|| bad("the fields do not unpack"))?;
    let fields: Vec<(u32, u64)> = tokens
        .iter()
        .zip(reps.as_chunks::<8>().0.iter())
        .map(|(&t, r)| (t as u32, u64::from_le_bytes(*r)))
        .collect();

    let mut s = Section {
        d: find("FIELDSETS")?,
        at: 0,
    };
    let count = s.count()?;
    let fieldsets: Vec<u32> = s.ints(count)?.into_iter().map(|v| v as u32).collect();
    // Every set ends, and none is long: a spec reads its set up to the end mark.
    let mut run = 0usize;
    for &f in &fieldsets {
        run = if f == NONE { 0 } else { run + 1 };
        if run > MAX_SET {
            return Err(bad("a set of fields has no end"));
        }
    }
    if run != 0 {
        return Err(bad("the last set of fields has no end"));
    }

    let mut s = Section {
        d: find("PATHS")?,
        at: 0,
    };
    let total = s.count()?;
    let encoded = s.count()?;
    let path_indexes = s.ints(encoded)?;
    let elements = s.ints(encoded)?;
    let jumps = s.ints(encoded)?;
    let (nodes, root) = build_tree(total, &path_indexes, &elements, &jumps, &names)?;

    let mut s = Section {
        d: find("SPECS")?,
        at: 0,
    };
    let count = s.count()?;
    let paths = s.ints(count)?;
    let sets = s.ints(count)?;
    let types = s.ints(count)?;
    let mut nodes = nodes;
    for i in 0..count {
        let (path, set) = (paths[i] as u32 as usize, sets[i] as u32);
        let node = nodes
            .get_mut(path)
            .ok_or_else(|| bad("a spec has no path"))?;
        if set as usize >= fieldsets.len() && set != NONE {
            return Err(bad("a spec names no fields"));
        }
        node.spec = types[i].clamp(1, 255) as u8;
        node.fields = set;
    }
    if root == NONE {
        return Err(bad("no root path"));
    }
    let store = CrateData {
        data,
        minor,
        strings,
        fields,
        fieldsets,
        budget: AtomicUsize::new(DECODE_BUDGET),
    };
    Ok(Layer::new(
        names,
        nodes,
        Store::Crate(Box::new(store)),
        root,
    ))
}

/// Rebuilds the tree of paths from its depth-first coding: for every entry its path index, the
/// token of its name (negative for a property) and a jump: `-2` leaf, `-1` only a child follows,
/// `0` only a sibling follows, above `0` the child follows and the sibling is that many entries on.
fn build_tree(
    total: usize,
    path_indexes: &[i32],
    elements: &[i32],
    jumps: &[i32],
    names: &Names,
) -> Result<(Vec<Node>, u32), ModelError> {
    let n = path_indexes.len();
    let blank = Node {
        parent: NONE,
        name: 0,
        kind: Kind::Root,
        spec: 0,
        first_child: NONE,
        next: NONE,
        fields: NONE,
    };
    if total < n {
        return Err(bad("more paths than the table has"));
    }
    // The table holds a node for every path, so it must not be much longer than the entries.
    if total > n.saturating_add(n / 2 + 64) {
        return Err(bad("the path table is longer than its entries"));
    }
    let mut bytes = 0usize;
    let mut nodes = vec![blank; total];
    let mut seen = vec![false; total];
    let mut pending: Vec<(usize, u32)> = Vec::new();
    let (mut i, mut parent, mut root) = (0usize, NONE, NONE);
    for _ in 0..n {
        if i >= n {
            return Err(bad("a path entry is missing"));
        }
        let this = i;
        i += 1;
        let at = path_indexes[this] as u32 as usize;
        if at >= total || std::mem::replace(&mut seen[at], true) {
            return Err(bad("a path index is wrong"));
        }
        let token = elements[this];
        let name = token.unsigned_abs();
        if name as usize >= names.len() {
            return Err(bad("a path names no token"));
        }
        let len = names.get(name).len();
        bytes += len;
        if len > MAX_NAME || bytes > MAX_PATH_BYTES {
            return Err(bad("the names of the paths are too long"));
        }
        let kind = if parent == NONE {
            Kind::Root
        } else if token < 0 {
            Kind::Prop
        } else if names.get(name).starts_with('{') {
            Kind::Variant
        } else {
            Kind::Prim
        };
        if parent == NONE && root == NONE {
            root = at as u32;
        }
        nodes[at] = Node {
            parent,
            name,
            kind,
            ..blank
        };
        let jump = jumps[this];
        let (child, sibling) = (jump > 0 || jump == -1, jump >= 0);
        if child {
            if sibling {
                let next = this as i64 + i64::from(jump);
                if next <= this as i64 || next >= n as i64 {
                    return Err(bad("a path jump is wrong"));
                }
                pending.push((next as usize, parent));
            }
            parent = at as u32;
        } else if !sibling {
            match pending.pop() {
                Some((next, up)) => (i, parent) = (next, up),
                None => break,
            }
        }
    }
    Ok((nodes, root))
}
