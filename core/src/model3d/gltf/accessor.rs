//! Reading accessors straight into the interleaved vertex and index buffers: every component type,
//! normalised integers, `byteStride` and sparse substitution.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ::gltf::json::accessor::{ComponentType, Type};
use ::gltf::json::validation::Checked;
use ::gltf::json::{self, Index};
use rayon::prelude::*;

use super::super::error::ModelError;
use super::super::scene::Vertex;

/// Elements per parallel work item.
const CHUNK: usize = 1 << 15;

pub(super) fn bad(message: impl Into<String>) -> ModelError {
    ModelError::Malformed(message.into())
}

/// The document and the bytes of its buffers.
pub(super) struct Ctx<'a> {
    pub root: &'a json::Root,
    /// One entry per buffer of the file; buffers that name the same data share it.
    pub buffers: Vec<Arc<Cow<'a, [u8]>>>,
    /// What the compressed parts of the file expanded to; read instead of the buffers.
    pub decoded: Decoded,
}

/// Data a compressed file keeps in its own coding, expanded once before the accessors are read.
#[derive(Default)]
pub(super) struct Decoded {
    /// Buffer views (meshopt) by index: the bytes and the `byteStride` they have.
    pub views: HashMap<usize, DecodedView>,
    /// Accessors (Draco) by index: every element, tightly packed, in the accessor's own type.
    pub accessors: HashMap<usize, Vec<u8>>,
    /// Index accessors of Draco strips, which hold the triangle list of the faces instead.
    pub lists: HashSet<usize>,
}

/// The bytes of a meshopt buffer view after decoding: `len` bytes from `offset` in `data` (the
/// decoders write integers, so the start is aligned to 4 bytes).
pub(super) struct DecodedView {
    pub data: Vec<u8>,
    pub offset: usize,
    pub len: usize,
    pub stride: Option<usize>,
}

impl DecodedView {
    pub fn bytes(&self) -> &[u8] {
        &self.data[self.offset..self.offset + self.len]
    }
}

/// A validated accessor: `data` starts at the first element and ends at the end of the last one.
pub(super) struct Acc<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub count: usize,
    pub ctype: ComponentType,
    pub normalized: bool,
    pub ncomp: usize,
    /// No buffer view: every element is zero before the sparse values are applied.
    pub zero: bool,
    pub sparse: Option<Sparse<'a>>,
}

pub(super) struct Sparse<'a> {
    pub count: usize,
    pub indices: &'a [u8],
    pub index_type: ComponentType,
    pub values: &'a [u8],
}

pub(super) fn comp_size(t: ComponentType) -> usize {
    match t {
        ComponentType::I8 | ComponentType::U8 => 1,
        ComponentType::I16 | ComponentType::U16 => 2,
        ComponentType::U32 | ComponentType::F32 => 4,
    }
}

fn to_usize(v: u64, what: &str) -> Result<usize, ModelError> {
    usize::try_from(v).map_err(|_| bad(format!("{what} is too large")))
}

impl<'a> Ctx<'a> {
    pub fn new(root: &'a json::Root, buffers: Vec<Arc<Cow<'a, [u8]>>>) -> Self {
        Self {
            root,
            buffers,
            decoded: Decoded::default(),
        }
    }

    pub fn view_bytes(
        &self,
        index: Index<json::buffer::View>,
    ) -> Result<(&[u8], Option<usize>), ModelError> {
        if let Some(view) = self.decoded.views.get(&index.value()) {
            return Ok((view.bytes(), view.stride));
        }
        let view = self
            .root
            .buffer_views
            .get(index.value())
            .ok_or_else(|| bad("a buffer view index is out of range"))?;
        let buffer = self
            .buffers
            .get(view.buffer.value())
            .ok_or_else(|| bad("a buffer index is out of range"))?;
        let start = to_usize(view.byte_offset.map_or(0, |o| o.0), "a buffer view offset")?;
        let len = to_usize(view.byte_length.0, "a buffer view length")?;
        let end = start
            .checked_add(len)
            .filter(|&e| e <= buffer.len())
            .ok_or_else(|| bad("a buffer view reaches past the end of its buffer"))?;
        let stride = view.byte_stride.map(|s| s.0).filter(|&s| s > 0);
        Ok((&buffer[start..end], stride))
    }

    pub fn accessor(&self, index: Index<json::Accessor>) -> Result<Acc<'_>, ModelError> {
        let a = self
            .root
            .accessors
            .get(index.value())
            .ok_or_else(|| bad("an accessor index is out of range"))?;
        let ctype = match a.component_type {
            Checked::Valid(c) => c.0,
            Checked::Invalid => return Err(bad("an accessor has an unknown component type")),
        };
        let ncomp = match a.type_ {
            Checked::Valid(Type::Scalar) => 1,
            Checked::Valid(Type::Vec2) => 2,
            Checked::Valid(Type::Vec3) => 3,
            Checked::Valid(Type::Vec4) => 4,
            Checked::Valid(_) => return Err(bad("an attribute accessor is a matrix")),
            Checked::Invalid => return Err(bad("an accessor has an unknown type")),
        };
        let count = to_usize(a.count.0, "an accessor count")?;
        let elem = ncomp * comp_size(ctype);
        if let Some(bytes) = self.decoded.accessors.get(&index.value()) {
            // A strip's indices are served as a triangle list of another length.
            let count = if self.decoded.lists.contains(&index.value()) {
                bytes.len() / elem
            } else {
                count
            };
            if count.checked_mul(elem) != Some(bytes.len()) {
                return Err(bad("a decoded accessor does not have the size it declares"));
            }
            return Ok(Acc {
                data: bytes,
                stride: elem,
                count,
                ctype,
                normalized: a.normalized,
                ncomp,
                zero: false,
                sparse: None,
            });
        }
        let (data, stride, zero) = match a.buffer_view {
            Some(view) => {
                let (bytes, view_stride) = self.view_bytes(view)?;
                let stride = view_stride.unwrap_or(elem);
                if stride < elem {
                    return Err(bad("a byteStride is smaller than its elements"));
                }
                let offset = to_usize(a.byte_offset.map_or(0, |o| o.0), "an accessor offset")?;
                let need = if count == 0 {
                    0
                } else {
                    (count - 1)
                        .checked_mul(stride)
                        .and_then(|n| n.checked_add(elem))
                        .ok_or_else(|| bad("an accessor is too large"))?
                };
                let end = offset
                    .checked_add(need)
                    .filter(|&e| e <= bytes.len())
                    .ok_or_else(|| bad("an accessor reaches past the end of its buffer view"))?;
                (&bytes[offset..end], stride, false)
            }
            None => (&[][..], elem, true),
        };
        let sparse = match &a.sparse {
            None => None,
            Some(s) => {
                let n = to_usize(s.count.0, "a sparse count")?;
                let index_type = match s.indices.component_type {
                    Checked::Valid(c) => c.0,
                    Checked::Invalid => return Err(bad("sparse indices have an unknown type")),
                };
                if !matches!(
                    index_type,
                    ComponentType::U8 | ComponentType::U16 | ComponentType::U32
                ) {
                    return Err(bad("sparse indices must be unsigned integers"));
                }
                let (ibytes, _) = self.view_bytes(s.indices.buffer_view)?;
                let ioff = to_usize(s.indices.byte_offset.0, "a sparse offset")?;
                let ilen = n
                    .checked_mul(comp_size(index_type))
                    .ok_or_else(|| bad("a sparse count is too large"))?;
                let indices = ioff
                    .checked_add(ilen)
                    .and_then(|e| ibytes.get(ioff..e))
                    .ok_or_else(|| bad("sparse indices reach past their buffer view"))?;
                let (vbytes, _) = self.view_bytes(s.values.buffer_view)?;
                let voff = to_usize(s.values.byte_offset.0, "a sparse offset")?;
                let vlen = n
                    .checked_mul(elem)
                    .ok_or_else(|| bad("a sparse count is too large"))?;
                let values = voff
                    .checked_add(vlen)
                    .and_then(|e| vbytes.get(voff..e))
                    .ok_or_else(|| bad("sparse values reach past their buffer view"))?;
                Some(Sparse {
                    count: n,
                    indices,
                    index_type,
                    values,
                })
            }
        };
        Ok(Acc {
            data,
            stride,
            count,
            ctype,
            normalized: a.normalized,
            ncomp,
            zero,
            sparse,
        })
    }
}

/// One component type: how to read it and what it becomes as `f32` or `u32`.
trait Component: Copy {
    const SIZE: usize;
    fn read(b: &[u8]) -> Self;
    fn to_f32(self, normalized: bool) -> f32;
    fn to_u32(self) -> u32;
}

macro_rules! component {
    ($t:ty, $size:expr, $max:expr, $read:expr) => {
        impl Component for $t {
            const SIZE: usize = $size;
            #[inline(always)]
            fn read(b: &[u8]) -> Self {
                $read(b)
            }
            #[inline(always)]
            fn to_f32(self, normalized: bool) -> f32 {
                if normalized {
                    (self as f32 / $max).max(-1.0)
                } else {
                    self as f32
                }
            }
            #[inline(always)]
            fn to_u32(self) -> u32 {
                self as u32
            }
        }
    };
}

component!(i8, 1, 127.0, |b: &[u8]| b[0] as i8);
component!(u8, 1, 255.0, |b: &[u8]| b[0]);
component!(i16, 2, 32767.0, |b: &[u8]| i16::from_le_bytes([b[0], b[1]]));
component!(u16, 2, 65535.0, |b: &[u8]| u16::from_le_bytes([b[0], b[1]]));
component!(u32, 4, 4_294_967_295.0, |b: &[u8]| u32::from_le_bytes([
    b[0], b[1], b[2], b[3]
]));

impl Component for f32 {
    const SIZE: usize = 4;
    #[inline(always)]
    fn read(b: &[u8]) -> Self {
        f32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
    #[inline(always)]
    fn to_f32(self, _normalized: bool) -> f32 {
        self
    }
    #[inline(always)]
    fn to_u32(self) -> u32 {
        self as u32
    }
}

fn element<T: Component, const N: usize>(b: &[u8], normalized: bool) -> [f32; N] {
    std::array::from_fn(|c| T::read(&b[c * T::SIZE..]).to_f32(normalized))
}

fn decode_one<const N: usize>(ctype: ComponentType, normalized: bool, b: &[u8]) -> [f32; N] {
    match ctype {
        ComponentType::I8 => element::<i8, N>(b, normalized),
        ComponentType::U8 => element::<u8, N>(b, normalized),
        ComponentType::I16 => element::<i16, N>(b, normalized),
        ComponentType::U16 => element::<u16, N>(b, normalized),
        ComponentType::U32 => element::<u32, N>(b, normalized),
        ComponentType::F32 => element::<f32, N>(b, normalized),
    }
}

fn read_index(ctype: ComponentType, b: &[u8]) -> u32 {
    match ctype {
        ComponentType::U8 => u8::read(b).to_u32(),
        ComponentType::U16 => u16::read(b).to_u32(),
        _ => u32::read(b),
    }
}

fn bulk<T: Component, const N: usize>(
    acc: &Acc,
    out: &mut [Vertex],
    set: &(impl Fn(&mut Vertex, [f32; N]) + Sync),
) {
    let work = |first: usize, chunk: &mut [Vertex]| {
        for (k, v) in chunk.iter_mut().enumerate() {
            let at = (first + k) * acc.stride;
            set(v, element::<T, N>(&acc.data[at..], acc.normalized));
        }
    };
    if out.len() > CHUNK {
        out.par_chunks_mut(CHUNK)
            .enumerate()
            .for_each(|(i, chunk)| work(i * CHUNK, chunk));
    } else {
        work(0, out);
    }
}

/// Writes the first `out.len()` elements of an `N`-component accessor into the vertices with `set`.
pub(super) fn fill<const N: usize>(
    acc: &Acc,
    out: &mut [Vertex],
    set: impl Fn(&mut Vertex, [f32; N]) + Sync,
) -> Result<(), ModelError> {
    if acc.ncomp != N {
        return Err(bad(format!(
            "an accessor has {} components where {N} are needed",
            acc.ncomp
        )));
    }
    if acc.count < out.len() {
        return Err(bad("an attribute has fewer elements than POSITION"));
    }
    if acc.zero {
        out.iter_mut().for_each(|v| set(v, [0.0; N]));
    } else {
        match acc.ctype {
            ComponentType::I8 => bulk::<i8, N>(acc, out, &set),
            ComponentType::U8 => bulk::<u8, N>(acc, out, &set),
            ComponentType::I16 => bulk::<i16, N>(acc, out, &set),
            ComponentType::U16 => bulk::<u16, N>(acc, out, &set),
            ComponentType::U32 => bulk::<u32, N>(acc, out, &set),
            ComponentType::F32 => bulk::<f32, N>(acc, out, &set),
        }
    }
    if let Some(s) = &acc.sparse {
        let elem = N * comp_size(acc.ctype);
        let isz = comp_size(s.index_type);
        for k in 0..s.count {
            let i = read_index(s.index_type, &s.indices[k * isz..]) as usize;
            if i >= acc.count {
                return Err(bad("a sparse index is out of range"));
            }
            if let Some(v) = out.get_mut(i) {
                set(
                    v,
                    decode_one::<N>(acc.ctype, acc.normalized, &s.values[k * elem..]),
                );
            }
        }
    }
    Ok(())
}

fn bulk_indices<T: Component>(acc: &Acc, out: &mut [u32], base: u32) -> u32 {
    let work = |first: usize, chunk: &mut [u32]| {
        let mut max = 0;
        for (k, o) in chunk.iter_mut().enumerate() {
            let v = T::read(&acc.data[(first + k) * acc.stride..]).to_u32();
            max = max.max(v);
            *o = base.wrapping_add(v);
        }
        max
    };
    if out.len() > CHUNK {
        out.par_chunks_mut(CHUNK)
            .enumerate()
            .map(|(i, chunk)| work(i * CHUNK, chunk))
            .max()
            .unwrap_or(0)
    } else {
        work(0, out)
    }
}

/// Reads the first `out.len()` values of a scalar integer accessor as `base + value`. Returns the
/// largest value read, before `base` is added.
pub(super) fn fill_indices(acc: &Acc, out: &mut [u32], base: u32) -> Result<u32, ModelError> {
    if acc.ncomp != 1
        || !matches!(
            acc.ctype,
            ComponentType::U8 | ComponentType::U16 | ComponentType::U32
        )
    {
        return Err(bad("indices must be a scalar unsigned integer accessor"));
    }
    if acc.count < out.len() {
        return Err(bad("an index accessor is shorter than it says"));
    }
    let mut max = if acc.zero {
        out.fill(base);
        0
    } else {
        match acc.ctype {
            ComponentType::U8 => bulk_indices::<u8>(acc, out, base),
            ComponentType::U16 => bulk_indices::<u16>(acc, out, base),
            _ => bulk_indices::<u32>(acc, out, base),
        }
    };
    if let Some(s) = &acc.sparse {
        let esz = comp_size(acc.ctype);
        let isz = comp_size(s.index_type);
        for k in 0..s.count {
            let i = read_index(s.index_type, &s.indices[k * isz..]) as usize;
            if i >= acc.count {
                return Err(bad("a sparse index is out of range"));
            }
            let v = read_index(acc.ctype, &s.values[k * esz..]);
            max = max.max(v);
            if let Some(o) = out.get_mut(i) {
                *o = base.wrapping_add(v);
            }
        }
    }
    Ok(max)
}

/// All the values of an index accessor.
pub(super) fn read_indices(acc: &Acc) -> Result<Vec<u32>, ModelError> {
    let mut out = vec![0u32; acc.count];
    fill_indices(acc, &mut out, 0)?;
    Ok(out)
}
