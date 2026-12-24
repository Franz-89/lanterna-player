//! Values of a binary layer, decoded on demand from the 8 byte value representation of a field:
//! the type, whether the value is an array, is stored in the representation itself, or is
//! compressed, and a payload that is the value or its offset. Arrays are read straight from the
//! file bytes into their final vectors. Anything that does not fit in the file is `None`.

use std::sync::atomic::Ordering::Relaxed;

use super::coding::{ints32, ints64};
use super::crate_file::{CrateData, Ctx, u32_at, u64_at};
use super::layer::{ListOp, NONE, Reference, Value};

const PAYLOAD: u64 = (1 << 48) - 1;
/// Most elements of one array.
const MAX_ARRAY: usize = 1 << 25;

mod ty {
    pub const BOOL: u8 = 1;
    pub const UCHAR: u8 = 2;
    pub const INT: u8 = 3;
    pub const UINT: u8 = 4;
    pub const INT64: u8 = 5;
    pub const UINT64: u8 = 6;
    pub const HALF: u8 = 7;
    pub const FLOAT: u8 = 8;
    pub const DOUBLE: u8 = 9;
    pub const STRING: u8 = 10;
    pub const TOKEN: u8 = 11;
    pub const ASSET: u8 = 12;
    pub const TOKEN_LIST_OP: u8 = 32;
    pub const STRING_LIST_OP: u8 = 33;
    pub const PATH_LIST_OP: u8 = 34;
    pub const REFERENCE_LIST_OP: u8 = 35;
    pub const PATH_VECTOR: u8 = 40;
    pub const TOKEN_VECTOR: u8 = 41;
    pub const SPECIFIER: u8 = 42;
    pub const PERMISSION: u8 = 43;
    pub const VARIABILITY: u8 = 44;
    pub const SELECTION: u8 = 45;
    pub const TIME_SAMPLES: u8 = 46;
    pub const DOUBLE_VECTOR: u8 = 48;
    pub const STRING_VECTOR: u8 = 50;
    pub const BLOCK: u8 = 51;
    pub const PAYLOAD_LIST_OP: u8 = 55;
    pub const TIME_CODE: u8 = 56;
}

#[derive(Clone, Copy, PartialEq)]
enum Comp {
    F64,
    F32,
    F16,
    I32,
}

/// The floats per element and their kind for the numeric types (vectors, quaternions, matrices).
fn shape(t: u8) -> Option<(usize, Comp, bool)> {
    use Comp::*;
    Some(match t {
        ty::HALF => (1, F16, false),
        ty::FLOAT => (1, F32, false),
        ty::DOUBLE | ty::TIME_CODE => (1, F64, false),
        13 => (4, F64, false),
        14 => (9, F64, false),
        15 => (16, F64, false),
        16 => (4, F64, true),
        17 => (4, F32, true),
        18 => (4, F16, true),
        19 => (2, F64, false),
        20 => (2, F32, false),
        21 => (2, F16, false),
        22 => (2, I32, false),
        23 => (3, F64, false),
        24 => (3, F32, false),
        25 => (3, F16, false),
        26 => (3, I32, false),
        27 => (4, F64, false),
        28 => (4, F32, false),
        29 => (4, F16, false),
        30 => (4, I32, false),
        _ => return None,
    })
}

impl Comp {
    fn size(self) -> usize {
        match self {
            Comp::F64 => 8,
            Comp::F32 | Comp::I32 => 4,
            Comp::F16 => 2,
        }
    }

    fn read(self, b: &[u8]) -> f64 {
        match self {
            Comp::F64 => f64::from_le_bytes(b[..8].try_into().unwrap_or([0; 8])),
            Comp::F32 => f64::from(f32::from_le_bytes(b[..4].try_into().unwrap_or([0; 4]))),
            Comp::F16 => f64::from(half(u16::from_le_bytes([b[0], b[1]]))),
            Comp::I32 => f64::from(i32::from_le_bytes(b[..4].try_into().unwrap_or([0; 4]))),
        }
    }
}

pub(super) fn half(h: u16) -> f32 {
    let (sign, exp, frac) = (
        u32::from(h >> 15),
        u32::from((h >> 10) & 31),
        u32::from(h & 1023),
    );
    let bits = match (exp, frac) {
        (0, 0) => sign << 31,
        (0, f) => {
            // A subnormal half is a normal float.
            let shift = f.leading_zeros() - 21;
            sign << 31 | (113 - shift) << 23 | ((f << shift) & 1023) << 13
        }
        (31, f) => sign << 31 | 0xFF << 23 | f << 13,
        (e, f) => sign << 31 | (e + 112) << 23 | f << 13,
    };
    f32::from_bits(bits)
}

impl CrateData {
    /// The field indices of the set that starts at `start`.
    pub(super) fn set(&self, start: u32) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.fieldsets
            .get(start as usize..)
            .unwrap_or(&[])
            .iter()
            .take_while(|&&f| f != NONE)
            .filter_map(|&f| self.fields.get(f as usize).copied())
    }

    /// The rep of the value `value` would decode: arrays that share their bytes share the rep.
    pub fn value_rep(&self, start: u32, cx: &Ctx) -> Option<u64> {
        let mut samples = None;
        for (t, rep) in self.set(start) {
            match cx.layer.names.get(t) {
                "default" => return Some(rep),
                "timeSamples" => samples = Some(rep),
                _ => {}
            }
        }
        samples
    }

    pub fn field(&self, start: u32, name: &str, cx: &Ctx) -> Option<Value> {
        let (_, rep) = self
            .set(start)
            .find(|&(t, _)| cx.layer.names.get(t) == name)?;
        self.decode(rep, cx)
    }

    /// The default value of an attribute, else its earliest time sample.
    pub fn value(&self, start: u32, cx: &Ctx) -> Option<Value> {
        let mut samples = None;
        for (t, rep) in self.set(start) {
            match cx.layer.names.get(t) {
                "default" => return self.decode(rep, cx),
                "timeSamples" => samples = Some(rep),
                _ => {}
            }
        }
        self.decode(samples?, cx)
    }

    fn bytes(&self, at: usize, len: usize) -> Option<&[u8]> {
        self.data.get(at..at.checked_add(len)?)
    }

    fn string(&self, index: u32, cx: &Ctx) -> String {
        let token = self.strings.get(index as usize).copied().unwrap_or(NONE);
        cx.layer.names.get(token).to_string()
    }

    pub(super) fn decode(&self, rep: u64, cx: &Ctx) -> Option<Value> {
        let t = (rep >> 48) as u8;
        let (array, inlined, compressed) = (rep >> 63 != 0, rep >> 62 & 1 != 0, rep >> 61 & 1 != 0);
        let p = rep & PAYLOAD;
        if t == ty::BLOCK {
            return Some(Value::Block);
        }
        if array {
            return self.array(t, p as usize, compressed, cx);
        }
        if inlined {
            return self.inlined(t, p, cx);
        }
        self.at_offset(t, p as usize, cx)
    }

    fn inlined(&self, t: u8, p: u64, cx: &Ctx) -> Option<Value> {
        Some(match t {
            ty::BOOL => Value::Bool(p & 0xFF != 0),
            ty::UCHAR => Value::Int(i64::from(p as u8)),
            ty::INT | ty::INT64 => Value::Int(i64::from(p as u32 as i32)),
            ty::UINT | ty::UINT64 => Value::Int(i64::from(p as u32)),
            ty::SPECIFIER | ty::PERMISSION | ty::VARIABILITY => Value::Int(p as i64),
            ty::HALF => Value::F(vec![f64::from(half(p as u16))]),
            ty::FLOAT | ty::DOUBLE | ty::TIME_CODE => {
                Value::F(vec![f64::from(f32::from_bits(p as u32))])
            }
            ty::TOKEN | ty::ASSET => Value::S(cx.layer.names.get(p as u32).to_string()),
            ty::STRING => Value::S(self.string(p as u32, cx)),
            ty::TOKEN_LIST_OP | ty::STRING_LIST_OP | ty::PATH_LIST_OP => {
                Value::Items(ListOp::default())
            }
            ty::REFERENCE_LIST_OP | ty::PAYLOAD_LIST_OP => Value::Refs(ListOp::default()),
            // Vectors and matrices whose entries are small whole numbers: one byte each, and
            // for a matrix only the diagonal.
            13..=30 => {
                let (dim, _, quat) = shape(t)?;
                if quat {
                    return None;
                }
                let bytes = p.to_le_bytes();
                let mut v = vec![0.0; dim];
                if t <= 15 {
                    let rows = if dim == 4 {
                        2
                    } else if dim == 9 {
                        3
                    } else {
                        4
                    };
                    for k in 0..rows {
                        v[k * rows + k] = f64::from(bytes[k] as i8);
                    }
                } else {
                    for k in 0..dim {
                        v[k] = f64::from(bytes[k] as i8);
                    }
                }
                Value::F(v)
            }
            _ => Value::Other,
        })
    }

    fn at_offset(&self, t: u8, at: usize, cx: &Ctx) -> Option<Value> {
        if let Some((dim, comp, quat)) = shape(t) {
            let b = self.bytes(at, dim * comp.size())?;
            let mut v: Vec<f64> = b.chunks_exact(comp.size()).map(|c| comp.read(c)).collect();
            if quat {
                v.rotate_right(1);
            }
            return Some(Value::F(v));
        }
        Some(match t {
            ty::INT | ty::UINT => Value::Int(i64::from(u32_at(&self.data, at)? as i32)),
            ty::INT64 | ty::UINT64 => Value::Int(u64_at(&self.data, at)? as i64),
            ty::TOKEN_VECTOR | ty::STRING_VECTOR | ty::PATH_VECTOR => {
                let n = usize::try_from(u64_at(&self.data, at)?).ok()?;
                let list = self.bytes(at + 8, n.checked_mul(4)?)?;
                let item = |i: u32| match t {
                    ty::TOKEN_VECTOR => cx.layer.names.get(i).to_string(),
                    ty::STRING_VECTOR => self.string(i, cx),
                    _ => cx.layer.path(i),
                };
                Value::Ss(
                    list.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| item(u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
                        .collect(),
                )
            }
            ty::DOUBLE_VECTOR => {
                let n = usize::try_from(u64_at(&self.data, at)?).ok()?;
                let list = self.bytes(at + 8, n.checked_mul(8)?)?;
                Value::Fs(
                    1,
                    list.as_chunks::<8>()
                        .0
                        .iter()
                        .map(|c| f64::from_le_bytes(*c) as f32)
                        .collect(),
                )
            }
            ty::SELECTION => {
                let n = usize::try_from(u64_at(&self.data, at)?).ok()?;
                let list = self.bytes(at + 8, n.checked_mul(8)?)?;
                Value::Sel(
                    list.as_chunks::<8>()
                        .0
                        .iter()
                        .map(|c| {
                            let a = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                            let b = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
                            (self.string(a, cx), self.string(b, cx))
                        })
                        .collect(),
                )
            }
            ty::TOKEN_LIST_OP | ty::STRING_LIST_OP | ty::PATH_LIST_OP => {
                self.list_op(t, at, cx).map(Value::Items)?
            }
            ty::REFERENCE_LIST_OP | ty::PAYLOAD_LIST_OP => {
                self.reference_op(t, at, cx).map(Value::Refs)?
            }
            ty::TIME_SAMPLES => self.first_sample(at, cx)?,
            _ => Value::Other,
        })
    }

    /// The value at the earliest time of a time sample list: an offset to the representation of
    /// the times, and after it an offset to the number of values and one representation each.
    fn first_sample(&self, at: usize, cx: &Ctx) -> Option<Value> {
        let jump = |from: usize| -> Option<usize> {
            let rel = u64_at(&self.data, from)? as i64;
            usize::try_from((from as i64).checked_add(rel)?).ok()
        };
        let times_rep = jump(at)?;
        // A time sample list inside another is not a thing: it would only be a loop.
        let plain = |rep: u64| (rep >> 48) as u8 != ty::TIME_SAMPLES;
        let times_rep_value = u64_at(&self.data, times_rep)?;
        if !plain(times_rep_value) {
            return None;
        }
        let times = self.decode(times_rep_value, cx)?;
        let values = jump(times_rep.checked_add(8)?)?;
        let n = usize::try_from(u64_at(&self.data, values)?).ok()?;
        let reps = self.bytes(values + 8, n.checked_mul(8)?)?;
        let Value::Fs(1, times) = times else {
            return None;
        };
        if times.len() != n || n == 0 {
            return None;
        }
        let first = (0..n).min_by(|&a, &b| times[a].total_cmp(&times[b]))?;
        let rep = u64_at(reps, first * 8)?;
        plain(rep).then(|| self.decode(rep, cx)).flatten()
    }

    fn list_op(&self, t: u8, at: usize, cx: &Ctx) -> Option<ListOp<String>> {
        let header = *self.data.get(at)?;
        let mut at = at + 1;
        let mut op = ListOp::default();
        let read = |present: bool, at: &mut usize| -> Option<Vec<String>> {
            if !present {
                return Some(Vec::new());
            }
            let n = usize::try_from(u64_at(&self.data, *at)?).ok()?;
            let list = self.bytes(*at + 8, n.checked_mul(4)?)?;
            *at += 8 + n * 4;
            Some(
                list.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| {
                        let i = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                        match t {
                            ty::TOKEN_LIST_OP => cx.layer.names.get(i).to_string(),
                            ty::STRING_LIST_OP => self.string(i, cx),
                            _ => cx.layer.path(i),
                        }
                    })
                    .collect(),
            )
        };
        let explicit = read(header & 2 != 0, &mut at)?;
        if header & 1 != 0 {
            op.explicit = Some(explicit);
        }
        op.add = read(header & 4 != 0, &mut at)?;
        op.prepend = read(header & 32 != 0, &mut at)?;
        op.append = read(header & 64 != 0, &mut at)?;
        op.delete = read(header & 8 != 0, &mut at)?;
        Some(op)
    }

    fn reference_op(&self, t: u8, at: usize, cx: &Ctx) -> Option<ListOp<Reference>> {
        let header = *self.data.get(at)?;
        let mut at = at + 1;
        let mut op = ListOp::default();
        let read = |present: bool, at: &mut usize| -> Option<Vec<Reference>> {
            if !present {
                return Some(Vec::new());
            }
            let n = usize::try_from(u64_at(&self.data, *at)?).ok()?;
            *at += 8;
            let mut out = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                let asset = self.string(u32_at(&self.data, *at)?, cx);
                let prim = cx.layer.path(u32_at(&self.data, *at + 4)?);
                *at += 8;
                // A layer offset (two doubles) and, for references, a dictionary of custom data.
                if t == ty::REFERENCE_LIST_OP || self.minor >= 8 {
                    *at += 16;
                }
                if t == ty::REFERENCE_LIST_OP {
                    let entries = usize::try_from(u64_at(&self.data, *at)?).ok()?;
                    *at = at.checked_add(8)?.checked_add(entries.checked_mul(12)?)?;
                    if *at > self.data.len() {
                        return None;
                    }
                }
                if out.len() >= 1 << 16 {
                    return None;
                }
                out.push(Reference { asset, prim });
            }
            Some(out)
        };
        let explicit = read(header & 2 != 0, &mut at)?;
        if header & 1 != 0 {
            op.explicit = Some(explicit);
        }
        op.add = read(header & 4 != 0, &mut at)?;
        op.prepend = read(header & 32 != 0, &mut at)?;
        op.append = read(header & 64 != 0, &mut at)?;
        op.delete = read(header & 8 != 0, &mut at)?;
        Some(op)
    }

    fn array(&self, t: u8, at: usize, compressed: bool, cx: &Ctx) -> Option<Value> {
        let empty = at == 0;
        let (n, mut at) = if empty {
            (0, 0)
        } else if self.minor >= 7 {
            (usize::try_from(u64_at(&self.data, at)?).ok()?, at + 8)
        } else {
            (u32_at(&self.data, at)? as usize, at + 4)
        };
        if n > MAX_ARRAY {
            return None;
        }
        // What an array takes when decoded counts against the layer, however often it is asked for.
        let cost = n.saturating_mul(16);
        if self
            .budget
            .try_update(Relaxed, Relaxed, |left| left.checked_sub(cost))
            .is_err()
        {
            return None;
        }
        if let Some((dim, comp, quat)) = shape(t) {
            if compressed && dim == 1 && matches!(comp, Comp::F32 | Comp::F64) {
                return self.floats(&mut at, n, comp.size());
            }
            let size = comp.size();
            let b = self.bytes(at, n.checked_mul(dim)?.checked_mul(size)?)?;
            let mut v: Vec<f32> = if comp == Comp::F32 {
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect()
            } else {
                b.chunks_exact(size).map(|c| comp.read(c) as f32).collect()
            };
            if quat {
                v.as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .for_each(|q| q.rotate_right(1));
            }
            return Some(Value::Fs(dim as u8, v));
        }
        Some(match t {
            ty::INT | ty::UINT => {
                if compressed {
                    let size = usize::try_from(u64_at(&self.data, at)?).ok()?;
                    Value::Is(ints32(self.bytes(at + 8, size)?, n)?)
                } else {
                    let b = self.bytes(at, n.checked_mul(4)?)?;
                    Value::Is(
                        b.as_chunks::<4>()
                            .0
                            .iter()
                            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                            .collect(),
                    )
                }
            }
            ty::INT64 | ty::UINT64 => {
                if compressed {
                    let size = usize::try_from(u64_at(&self.data, at)?).ok()?;
                    Value::Ls(ints64(self.bytes(at + 8, size)?, n)?)
                } else {
                    let b = self.bytes(at, n.checked_mul(8)?)?;
                    Value::Ls(
                        b.as_chunks::<8>()
                            .0
                            .iter()
                            .map(|c| i64::from_le_bytes(*c))
                            .collect(),
                    )
                }
            }
            ty::UCHAR => Value::Is(self.bytes(at, n)?.iter().map(|&b| i32::from(b)).collect()),
            ty::TOKEN | ty::ASSET | ty::STRING => {
                let b = self.bytes(at, n.checked_mul(4)?)?;
                Value::Ss(
                    b.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| {
                            let i = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                            if t == ty::STRING {
                                self.string(i, cx)
                            } else {
                                cx.layer.names.get(i).to_string()
                            }
                        })
                        .collect(),
                )
            }
            _ => Value::Other,
        })
    }

    /// A compressed array of floats or doubles: the whole numbers among them coded as integers,
    /// or a table of the distinct values and an integer per element that picks one.
    fn floats(&self, at: &mut usize, n: usize, width: usize) -> Option<Value> {
        let code = *self.data.get(*at)?;
        *at += 1;
        let ints = |at: &mut usize| -> Option<Vec<i32>> {
            let size = usize::try_from(u64_at(&self.data, *at)?).ok()?;
            let out = ints32(self.bytes(*at + 8, size)?, n)?;
            *at += 8 + size;
            Some(out)
        };
        match code {
            b'i' => Some(Value::Fs(
                1,
                ints(at)?.into_iter().map(|i| i as f32).collect(),
            )),
            b't' => {
                let lut_size = u32_at(&self.data, *at)? as usize;
                *at += 4;
                let lut = self.lut(at, lut_size, width)?;
                let picks = ints(at)?;
                let mut out = Vec::with_capacity(n);
                for i in picks {
                    out.push(*lut.get(usize::try_from(i).ok()?)?);
                }
                Some(Value::Fs(1, out))
            }
            _ => None,
        }
    }

    fn lut(&self, at: &mut usize, size: usize, width: usize) -> Option<Vec<f32>> {
        let b = self.bytes(*at, size.checked_mul(width)?)?;
        *at += size * width;
        Some(if width == 4 {
            b.as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect()
        } else {
            b.as_chunks::<8>()
                .0
                .iter()
                .map(|c| f64::from_le_bytes(*c) as f32)
                .collect()
        })
    }
}
