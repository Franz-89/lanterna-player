//! Makes small `.blend` files for the tests, in the layouts of several Blender versions: a table of
//! structures (only the members the reader looks at), blocks written from named values, and the
//! containers (plain, gzip, zstd; 32 and 64 bit pointers; either byte order; the 5.0 header).

use std::collections::HashMap;
use std::io::Write;

/// The kind of container a file gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Head {
    /// `BLENDER-v280`: 64-bit pointers, little endian.
    Old64,
    /// `BLENDER_V279`: 32-bit pointers, big endian.
    Old32Big,
    /// `BLENDER17-01v0500`.
    New5,
}

/// A value of a member.
#[derive(Clone)]
pub enum V<'a> {
    I(i64),
    F(f32),
    Fs(&'a [f32]),
    /// An address.
    P(u64),
    /// Text for a `char` array.
    S(&'a str),
    /// Raw bytes for an array of anything.
    B(&'a [u8]),
}

pub struct Dna {
    pub le: bool,
    pub ptr: usize,
    structs: Vec<(String, Vec<(String, String)>)>,
    sizes: HashMap<String, usize>,
}

const BASIC: [(&str, usize); 10] = [
    ("char", 1),
    ("uchar", 1),
    ("short", 2),
    ("ushort", 2),
    ("int", 4),
    ("float", 4),
    ("int64_t", 8),
    ("uint64_t", 8),
    ("int8_t", 1),
    ("void", 0),
];

/// The members of a structure as `"type name"` texts: `"int totvert"`, `"void *first"`,
/// `"char name[66]"`.
fn split_member(text: &str) -> (String, String) {
    let (ty, name) = text.split_once(' ').expect("type and name");
    (ty.to_owned(), name.to_owned())
}

fn dims(name: &str) -> usize {
    let mut n = 1;
    let mut rest = name;
    while let Some(i) = rest.find('[') {
        let end = rest.find(']').unwrap();
        n *= rest[i + 1..end].parse::<usize>().unwrap();
        rest = &rest[end + 1..];
    }
    n
}

impl Dna {
    pub fn new(le: bool, ptr: usize, structs: &[(&str, &[&str])]) -> Self {
        let mut me = Dna {
            le,
            ptr,
            structs: Vec::new(),
            sizes: BASIC.iter().map(|&(n, s)| (n.to_owned(), s)).collect(),
        };
        for (name, members) in structs {
            let members: Vec<(String, String)> = members.iter().map(|m| split_member(m)).collect();
            let size = members
                .iter()
                .map(|(t, n)| me.member_size(t, n))
                .sum::<usize>();
            me.sizes.insert((*name).to_owned(), size);
            me.structs.push(((*name).to_owned(), members));
        }
        me
    }

    fn member_size(&self, ty: &str, name: &str) -> usize {
        let each = if name.starts_with('*') {
            self.ptr
        } else {
            self.sizes[ty]
        };
        each * dims(name)
    }

    pub fn index(&self, name: &str) -> u32 {
        self.structs.iter().position(|s| s.0 == name).unwrap() as u32
    }

    pub fn size(&self, name: &str) -> usize {
        self.sizes[name]
    }

    fn put(&self, out: &mut [u8], v: &V, size: usize) {
        let int = |n: i64, out: &mut [u8]| {
            let b = n.to_le_bytes();
            let b8 = n.to_be_bytes();
            for i in 0..size {
                out[i] = if self.le { b[i] } else { b8[8 - size + i] };
            }
        };
        match v {
            V::I(n) => int(*n, out),
            V::P(p) => int(*p as i64, out),
            V::F(f) => out[..4].copy_from_slice(&if self.le {
                f.to_le_bytes()
            } else {
                f.to_be_bytes()
            }),
            V::Fs(fs) => {
                for (i, f) in fs.iter().enumerate() {
                    out[4 * i..4 * i + 4].copy_from_slice(&if self.le {
                        f.to_le_bytes()
                    } else {
                        f.to_be_bytes()
                    });
                }
            }
            V::S(s) => out[..s.len()].copy_from_slice(s.as_bytes()),
            V::B(b) => out[..b.len()].copy_from_slice(b),
        }
    }

    /// The bytes of a structure with the named members set (the rest zero).
    pub fn emit(&self, name: &str, values: &[(&str, V)]) -> Vec<u8> {
        let (_, members) = &self.structs[self.index(name) as usize];
        let mut out = vec![0u8; self.size(name)];
        let mut at = 0;
        for (t, n) in members {
            let size = self.member_size(t, n);
            let plain = n.trim_start_matches('*');
            let plain = plain.split('[').next().unwrap();
            if let Some((_, v)) = values.iter().find(|(k, _)| *k == plain) {
                let element = if n.starts_with('*') {
                    self.ptr
                } else {
                    self.sizes[t.as_str()]
                };
                self.put(&mut out[at..at + size], v, element);
            }
            at += size;
        }
        for (k, _) in values {
            assert!(
                members
                    .iter()
                    .any(|(_, n)| n.trim_start_matches('*').split('[').next() == Some(k)),
                "{name} has no member {k}"
            );
        }
        out
    }

    /// The `DNA1` block.
    fn block(&self) -> Vec<u8> {
        let mut names: Vec<String> = Vec::new();
        let mut types: Vec<String> = BASIC.iter().map(|b| b.0.to_owned()).collect();
        for (s, members) in &self.structs {
            types.push(s.clone());
            for (_, n) in members {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
        }
        let u32b = |v: u32| {
            if self.le {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let u16b = |v: u16| {
            if self.le {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let align = |out: &mut Vec<u8>| {
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        };
        let mut out = b"SDNA".to_vec();
        out.extend(b"NAME");
        out.extend(u32b(names.len() as u32));
        for n in &names {
            out.extend(n.as_bytes());
            out.push(0);
        }
        align(&mut out);
        out.extend(b"TYPE");
        out.extend(u32b(types.len() as u32));
        for t in &types {
            out.extend(t.as_bytes());
            out.push(0);
        }
        align(&mut out);
        out.extend(b"TLEN");
        for t in &types {
            out.extend(u16b(self.sizes[t] as u16));
        }
        align(&mut out);
        out.extend(b"STRC");
        out.extend(u32b(self.structs.len() as u32));
        for (s, members) in &self.structs {
            out.extend(u16b(types.iter().position(|t| t == s).unwrap() as u16));
            out.extend(u16b(members.len() as u16));
            for (t, n) in members {
                out.extend(u16b(types.iter().position(|x| x == t).unwrap() as u16));
                out.extend(u16b(names.iter().position(|x| x == n).unwrap() as u16));
            }
        }
        out
    }
}

/// A block of a file being written: code, structure index, address, count, bytes.
type Piece = ([u8; 4], u32, u64, u64, Vec<u8>);

/// A file being written: blocks in order.
pub struct Blend<'a> {
    pub dna: &'a Dna,
    head: Head,
    version: &'a str,
    blocks: Vec<Piece>,
}

impl<'a> Blend<'a> {
    pub fn new(dna: &'a Dna, head: Head, version: &'a str) -> Self {
        Self {
            dna,
            head,
            version,
            blocks: Vec::new(),
        }
    }

    /// A block with a structure. `code` is `ID` codes like `"OB"` or `"DATA"`.
    pub fn add(&mut self, code: &str, st: &str, old: u64, values: &[(&str, V)]) {
        let data = self.dna.emit(st, values);
        self.raw(code, self.dna.index(st), old, 1, data);
    }

    /// A block of `count` structures of one kind.
    pub fn array(&mut self, code: &str, st: &str, old: u64, items: Vec<Vec<u8>>) {
        let n = items.len() as u64;
        self.raw(code, self.dna.index(st), old, n, items.concat());
    }

    /// A block of raw bytes (a pointer array, a table of numbers).
    pub fn bytes(&mut self, old: u64, data: Vec<u8>) {
        self.raw("DATA", 0, old, 1, data);
    }

    pub fn raw(&mut self, code: &str, sdna: u32, old: u64, nr: u64, data: Vec<u8>) {
        let mut c = [0u8; 4];
        c[..code.len()].copy_from_slice(code.as_bytes());
        self.blocks.push((c, sdna, old, nr, data));
    }

    pub fn ints(&self, values: &[i32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| {
                if self.dna.le {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                }
            })
            .collect()
    }

    pub fn floats(&self, values: &[f32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| {
                if self.dna.le {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                }
            })
            .collect()
    }

    pub fn pointers(&self, values: &[u64]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|&v| {
                let b = if self.dna.le {
                    v.to_le_bytes().to_vec()
                } else {
                    v.to_be_bytes().to_vec()
                };
                if self.dna.ptr == 8 {
                    b
                } else if self.dna.le {
                    b[..4].to_vec()
                } else {
                    b[4..].to_vec()
                }
            })
            .collect()
    }

    /// The finished file.
    pub fn finish(mut self) -> Vec<u8> {
        let dna = self.dna.block();
        self.blocks.push((*b"DNA1", 0, 0, 1, dna));
        self.blocks.push((*b"ENDB", 0, 0, 0, Vec::new()));
        let le = self.dna.le;
        let mut out = match self.head {
            Head::Old64 => format!("BLENDER-v{}", self.version).into_bytes(),
            Head::Old32Big => format!("BLENDER_V{}", self.version).into_bytes(),
            Head::New5 => format!("BLENDER17-01v{}", self.version).into_bytes(),
        };
        for (code, sdna, old, nr, data) in &self.blocks {
            let i32b = |v: i32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
            let u64b = |v: u64| if le { v.to_le_bytes() } else { v.to_be_bytes() };
            out.extend(code);
            match self.head {
                Head::New5 => {
                    out.extend(i32b(*sdna as i32));
                    out.extend(u64b(*old));
                    out.extend(u64b(data.len() as u64));
                    out.extend(u64b(*nr));
                }
                _ => {
                    out.extend(i32b(data.len() as i32));
                    if self.dna.ptr == 8 {
                        out.extend(u64b(*old));
                    } else {
                        out.extend(i32b(*old as u32 as i32));
                    }
                    out.extend(i32b(*sdna as i32));
                    out.extend(i32b(*nr as i32));
                }
            }
            out.extend(data);
        }
        out
    }
}

pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(bytes).unwrap();
    e.finish().unwrap()
}

/// zstd frames of raw blocks, `chunk` bytes of the input each, then a skippable frame (the shape
/// of what Blender writes).
pub fn zstd(bytes: &[u8], chunk: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for part in bytes.chunks(chunk) {
        out.extend([0x28, 0xb5, 0x2f, 0xfd]);
        // Single segment, four bytes of content size.
        out.push(0xA0);
        out.extend((part.len() as u32).to_le_bytes());
        let header = (part.len() as u32) << 3 | 1;
        out.extend(&header.to_le_bytes()[..3]);
        out.extend(part);
    }
    out.extend(0x184D_2A5Eu32.to_le_bytes());
    out.extend(8u32.to_le_bytes());
    out.extend([0u8; 8]);
    out
}
