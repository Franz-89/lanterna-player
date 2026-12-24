//! A small writer of the binary layer format, for tests: a tree of specs with fields becomes a
//! file with every section the reader needs. Blocks are stored as LZ4 literals, which every reader
//! must take, and integers use all three widths of the delta coding.

// A writer for every kind of value; each test uses the few it needs.
#![allow(dead_code)]
use std::collections::HashMap;

pub(super) enum Val<'a> {
    Spec(u8),
    Token(&'a str),
    Int(i32),
    Bool(bool),
    Float(f32),
    Vec3Floats(&'a [f32]),
    Vec2Floats(&'a [f32]),
    Ints(&'a [i32]),
    /// Integers in the delta coding.
    IntsCoded(&'a [i32]),
    Ints64Coded(&'a [i64]),
    /// Floats that are whole numbers, in the `i` coding.
    FloatsCoded(&'a [f32]),
    /// Floats through a table of the distinct values.
    FloatsTable(&'a [f32]),
    Tokens(&'a [&'a str]),
    /// An explicit list of paths.
    Paths(&'a [&'a str]),
    Vec3Double([f64; 3]),
    Matrix([f64; 16]),
    Raw(u64),
}

pub(super) struct Spec<'a> {
    pub name: &'a str,
    /// 6 prim, 1 attribute, 8 relationship, 7 the pseudo root.
    pub kind: u32,
    pub fields: Vec<(&'a str, Val<'a>)>,
    pub kids: Vec<Spec<'a>>,
}

pub(super) fn prim<'a>(
    name: &'a str,
    type_name: &'a str,
    fields: Vec<(&'a str, Val<'a>)>,
    kids: Vec<Spec<'a>>,
) -> Spec<'a> {
    let mut all = vec![("specifier", Val::Spec(0))];
    if !type_name.is_empty() {
        all.push(("typeName", Val::Token(type_name)));
    }
    all.extend(fields);
    Spec {
        name,
        kind: 6,
        fields: all,
        kids,
    }
}

pub(super) fn attr<'a>(name: &'a str, type_name: &'a str, value: Val<'a>) -> Spec<'a> {
    Spec {
        name,
        kind: 1,
        fields: vec![("typeName", Val::Token(type_name)), ("default", value)],
        kids: Vec::new(),
    }
}

pub(super) fn rel<'a>(name: &'a str, targets: &'a [&'a str]) -> Spec<'a> {
    Spec {
        name,
        kind: 8,
        fields: vec![("targetPaths", Val::Paths(targets))],
        kids: Vec::new(),
    }
}

/// LZ4 of literals only, in the framing of the format.
pub(super) fn pack(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8];
    let n = raw.len();
    out.push(if n < 15 { (n as u8) << 4 } else { 0xF0 });
    if n >= 15 {
        let mut left = n - 15;
        while left >= 255 {
            out.push(255);
            left -= 255;
        }
        out.push(left as u8);
    }
    out.extend_from_slice(raw);
    out
}

macro_rules! coder {
    ($name:ident, $t:ty, $small:ty, $medium:ty) => {
        pub(super) fn $name(values: &[$t]) -> Vec<u8> {
            let mut codes = vec![0u8; values.len().div_ceil(4)];
            let mut extra = Vec::new();
            let mut prev: $t = 0;
            for (i, &v) in values.iter().enumerate() {
                let delta = v.wrapping_sub(prev);
                prev = v;
                let code = if delta == 0 {
                    0
                } else if <$small>::try_from(delta).is_ok() {
                    extra.extend_from_slice(&(delta as $small).to_le_bytes());
                    1
                } else if <$medium>::try_from(delta).is_ok() {
                    extra.extend_from_slice(&(delta as $medium).to_le_bytes());
                    2
                } else {
                    extra.extend_from_slice(&delta.to_le_bytes());
                    3
                };
                codes[i / 4] |= code << ((i % 4) * 2);
            }
            let mut raw = (0 as $t).to_le_bytes().to_vec();
            raw.extend(codes);
            raw.extend(extra);
            pack(&raw)
        }
    };
}

coder!(code_ints, i32, i8, i16);
coder!(code_ints64, i64, i16, i32);

fn put(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn sized(out: &mut Vec<u8>, data: &[u8]) {
    put(out, data.len() as u64);
    out.extend_from_slice(data);
}

#[derive(Default)]
struct Tables {
    tokens: Vec<String>,
    token_of: HashMap<String, u32>,
    fields: Vec<(u32, u64)>,
}

impl Tables {
    fn token(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.token_of.get(s) {
            return i;
        }
        self.tokens.push(s.to_string());
        self.token_of
            .insert(s.to_string(), self.tokens.len() as u32 - 1);
        self.tokens.len() as u32 - 1
    }
}

struct Flat<'a> {
    spec: &'a Spec<'a>,
    path: String,
    /// Entries of the subtree, itself included.
    size: usize,
    sibling: bool,
}

fn flatten<'a>(spec: &'a Spec<'a>, parent: &str, sibling: bool, out: &mut Vec<Flat<'a>>) {
    let path = match (parent, spec.kind) {
        ("", 7) => "/".to_string(),
        ("/", 1 | 8) => format!("/.{}", spec.name),
        ("/", _) => format!("/{}", spec.name),
        (p, 1 | 8) => format!("{p}.{}", spec.name),
        (p, _) => format!("{p}/{}", spec.name),
    };
    let at = out.len();
    out.push(Flat {
        spec,
        path: path.clone(),
        size: 0,
        sibling,
    });
    for (i, k) in spec.kids.iter().enumerate() {
        flatten(k, &path, i + 1 < spec.kids.len(), out);
    }
    out[at].size = out.len() - at;
}

fn rep(t: &mut Tables, body: &mut Vec<u8>, paths: &HashMap<String, u32>, v: &Val) -> u64 {
    const ARRAY: u64 = 1 << 63;
    const INLINED: u64 = 1 << 62;
    const COMPRESSED: u64 = 1 << 61;
    let head = |ty: u64| ty << 48;
    let at = |body: &Vec<u8>| body.len() as u64;
    match v {
        Val::Spec(s) => head(42) | INLINED | u64::from(*s),
        Val::Token(s) => head(11) | INLINED | u64::from(t.token(s)),
        Val::Int(i) => head(3) | INLINED | u64::from(*i as u32),
        Val::Bool(b) => head(1) | INLINED | u64::from(*b),
        Val::Float(f) => head(8) | INLINED | u64::from(f.to_bits()),
        Val::Raw(r) => *r,
        Val::Vec3Floats(f) | Val::Vec2Floats(f) => {
            let (ty, dim) = if matches!(v, Val::Vec3Floats(_)) {
                (24, 3)
            } else {
                (20, 2)
            };
            let p = at(body);
            put(body, (f.len() / dim) as u64);
            f.iter()
                .for_each(|x| body.extend_from_slice(&x.to_le_bytes()));
            head(ty) | ARRAY | p
        }
        Val::Ints(i) => {
            let p = at(body);
            put(body, i.len() as u64);
            i.iter()
                .for_each(|x| body.extend_from_slice(&x.to_le_bytes()));
            head(3) | ARRAY | p
        }
        Val::IntsCoded(i) => {
            let p = at(body);
            put(body, i.len() as u64);
            sized(body, &code_ints(i));
            head(3) | ARRAY | COMPRESSED | p
        }
        Val::Ints64Coded(i) => {
            let p = at(body);
            put(body, i.len() as u64);
            sized(body, &code_ints64(i));
            head(5) | ARRAY | COMPRESSED | p
        }
        Val::FloatsCoded(f) => {
            let p = at(body);
            put(body, f.len() as u64);
            body.push(b'i');
            let ints: Vec<i32> = f.iter().map(|&x| x as i32).collect();
            sized(body, &code_ints(&ints));
            head(8) | ARRAY | COMPRESSED | p
        }
        Val::FloatsTable(f) => {
            let p = at(body);
            put(body, f.len() as u64);
            body.push(b't');
            let mut table: Vec<f32> = Vec::new();
            let picks: Vec<i32> = f
                .iter()
                .map(
                    |x| match table.iter().position(|y| y.to_bits() == x.to_bits()) {
                        Some(i) => i as i32,
                        None => {
                            table.push(*x);
                            table.len() as i32 - 1
                        }
                    },
                )
                .collect();
            body.extend_from_slice(&(table.len() as u32).to_le_bytes());
            table
                .iter()
                .for_each(|x| body.extend_from_slice(&x.to_le_bytes()));
            sized(body, &code_ints(&picks));
            head(8) | ARRAY | COMPRESSED | p
        }
        Val::Tokens(list) => {
            let p = at(body);
            put(body, list.len() as u64);
            for s in *list {
                let i = t.token(s);
                body.extend_from_slice(&i.to_le_bytes());
            }
            head(41) | p
        }
        Val::Paths(list) => {
            let p = at(body);
            body.push(3);
            put(body, list.len() as u64);
            for s in *list {
                body.extend_from_slice(&paths.get(*s).copied().unwrap_or(0).to_le_bytes());
            }
            head(34) | p
        }
        Val::Vec3Double(d) => {
            let p = at(body);
            d.iter()
                .for_each(|x| body.extend_from_slice(&x.to_le_bytes()));
            head(23) | p
        }
        Val::Matrix(m) => {
            let p = at(body);
            m.iter()
                .for_each(|x| body.extend_from_slice(&x.to_le_bytes()));
            head(15) | p
        }
    }
}

/// The bytes of a layer whose pseudo root has these children.
pub(super) fn write(children: Vec<Spec>) -> Vec<u8> {
    write_with(children, |_| {})
}

/// The same, with a chance to change the path entries (index, token, jump) before they are coded.
pub(super) fn write_with(
    children: Vec<Spec>,
    damage: impl FnOnce(&mut [(i32, i32, i32)]),
) -> Vec<u8> {
    let root = Spec {
        name: "",
        kind: 7,
        fields: Vec::new(),
        kids: children,
    };
    let mut flat = Vec::new();
    flatten(&root, "", false, &mut flat);
    let paths: HashMap<String, u32> = flat
        .iter()
        .enumerate()
        .map(|(i, f)| (f.path.clone(), i as u32))
        .collect();

    let mut t = Tables::default();
    t.token("");
    let mut body = vec![0u8; 88];
    let mut sets: Vec<i32> = Vec::new();
    let mut specs = Vec::new();
    let mut entries = Vec::new();
    for (i, f) in flat.iter().enumerate() {
        let start = sets.len() as i32;
        for (name, v) in &f.spec.fields {
            let r = rep(&mut t, &mut body, &paths, v);
            let tok = t.token(name);
            t.fields.push((tok, r));
            sets.push(t.fields.len() as i32 - 1);
        }
        sets.push(-1);
        specs.push((i as i32, start, f.spec.kind as i32));
        let tok = t.token(f.spec.name) as i32;
        let token = if matches!(f.spec.kind, 1 | 8) {
            -tok
        } else {
            tok
        };
        let jump = match (f.size > 1, f.sibling) {
            (true, true) => f.size as i32,
            (true, false) => -1,
            (false, true) => 0,
            (false, false) => -2,
        };
        entries.push((i as i32, token, jump));
    }
    damage(&mut entries);

    let mut sections: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut blob = Vec::new();
    t.tokens.iter().for_each(|s| {
        blob.extend_from_slice(s.as_bytes());
        blob.push(0);
    });
    let mut s = Vec::new();
    put(&mut s, t.tokens.len() as u64);
    put(&mut s, blob.len() as u64);
    sized(&mut s, &pack(&blob));
    sections.push(("TOKENS", s));
    sections.push(("STRINGS", 0u64.to_le_bytes().to_vec()));
    let mut s = Vec::new();
    put(&mut s, t.fields.len() as u64);
    let toks: Vec<i32> = t.fields.iter().map(|f| f.0 as i32).collect();
    sized(&mut s, &code_ints(&toks));
    let reps: Vec<u8> = t.fields.iter().flat_map(|f| f.1.to_le_bytes()).collect();
    sized(&mut s, &pack(&reps));
    sections.push(("FIELDS", s));
    let mut s = Vec::new();
    put(&mut s, sets.len() as u64);
    sized(&mut s, &code_ints(&sets));
    sections.push(("FIELDSETS", s));
    let mut s = Vec::new();
    put(&mut s, flat.len() as u64);
    put(&mut s, entries.len() as u64);
    for k in 0..3 {
        let col: Vec<i32> = entries.iter().map(|e| [e.0, e.1, e.2][k]).collect();
        sized(&mut s, &code_ints(&col));
    }
    sections.push(("PATHS", s));
    let mut s = Vec::new();
    put(&mut s, specs.len() as u64);
    for k in 0..3 {
        let col: Vec<i32> = specs.iter().map(|e| [e.0, e.1, e.2][k]).collect();
        sized(&mut s, &code_ints(&col));
    }
    sections.push(("SPECS", s));

    let mut toc = Vec::new();
    put(&mut toc, sections.len() as u64);
    for (name, data) in &sections {
        let mut n = name.as_bytes().to_vec();
        n.resize(16, 0);
        toc.extend(n);
        put(&mut toc, body.len() as u64);
        put(&mut toc, data.len() as u64);
        body.extend_from_slice(data);
    }
    let toc_at = body.len() as u64;
    body.extend(toc);
    body[..8].copy_from_slice(b"PXR-USDC");
    body[8..11].copy_from_slice(&[0, 8, 0]);
    body[16..24].copy_from_slice(&toc_at.to_le_bytes());
    body
}
