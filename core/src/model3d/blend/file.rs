//! The `.blend` container: unpacking (gzip, zstd), the header, the block table and pointer lookup.
//!
//! A pointer in the file is the address the data had in Blender's memory. It is never followed: it
//! is looked up in the table of blocks (sorted by that address) and gives a slice of the block it
//! falls into, so a hostile pointer finds nothing, never memory outside the file.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io::Read;

use super::super::error::ModelError;
use super::dna::{Dna, Field};

/// Largest unpacked file. A compressed file can be a few kilobytes of a very long run, so the
/// size is enforced while unpacking.
pub(crate) const MAX_UNPACKED: usize = 1 << 30;
/// Most blocks of one file (a scene of a million objects has fewer); the tables of the blocks
/// take memory in proportion.
pub(crate) const MAX_BLOCKS: usize = 1 << 21;

/// A group no block has: lookups with it find IDs only.
pub(crate) const NO_GROUP: u32 = u32::MAX;

/// Largest zstd frame window accepted (the format allows far more).
const MAX_WINDOW: u64 = 128 << 20;

fn bad(message: impl Into<String>) -> ModelError {
    ModelError::malformed(message)
}

/// The bytes of the file as Blender wrote them: the input itself, or its gzip or zstd unpacking.
pub(crate) fn unpack(bytes: &[u8]) -> Result<Cow<'_, [u8]>, ModelError> {
    unpack_up_to(bytes, MAX_UNPACKED, false)
}

/// Like [`unpack`] but stops after `limit` bytes. A file that unpacks to more is an error, or just
/// cut there when `cut` is set (the start of a file holds its preview).
pub(crate) fn unpack_up_to(
    bytes: &[u8],
    limit: usize,
    cut: bool,
) -> Result<Cow<'_, [u8]>, ModelError> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        let read = flate2::read::MultiGzDecoder::new(bytes)
            .take(limit as u64 + 1)
            .read_to_end(&mut out);
        // A file cut short on purpose (only its start was read) gives what it had.
        if let Err(e) = read
            && !(cut && !out.is_empty())
        {
            return Err(bad(format!("the compressed file is damaged: {e}")));
        }
        return finish_unpacked(out, limit, cut);
    }
    if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return finish_unpacked(unzstd(bytes, limit, cut)?, limit, cut);
    }
    Ok(Cow::Borrowed(bytes))
}

fn finish_unpacked(
    mut out: Vec<u8>,
    limit: usize,
    cut: bool,
) -> Result<Cow<'static, [u8]>, ModelError> {
    if out.len() > limit {
        if !cut {
            return Err(bad("the file is too large"));
        }
        out.truncate(limit);
    }
    Ok(Cow::Owned(out))
}

/// Blender's zstd files are a run of frames followed by a skippable frame (the seek table). Stops
/// once more than `limit` bytes are out.
fn unzstd(bytes: &[u8], limit: usize, cut: bool) -> Result<Vec<u8>, ModelError> {
    let mut source = bytes;
    let mut out = Vec::new();
    while out.len() <= limit {
        let Some((magic, rest)) = source.split_first_chunk::<4>() else {
            break;
        };
        let magic = u32::from_le_bytes(*magic);
        if magic & 0xFFFF_FFF0 == 0x184D_2A50 {
            let Some((len, rest)) = rest.split_first_chunk::<4>() else {
                break;
            };
            let len = u32::from_le_bytes(*len) as usize;
            source = rest.get(len..).unwrap_or(&[]);
            continue;
        }
        if magic != 0xFD2F_B528 {
            break;
        }
        let before = (out.len(), source.len());
        let mut decoder = match ruzstd::decoding::StreamingDecoder::new_with_max_window_size(
            &mut source,
            MAX_WINDOW,
        ) {
            Ok(d) => d,
            Err(_) if cut && !out.is_empty() => break,
            Err(e) => return Err(bad(format!("the compressed file is damaged: {e}"))),
        };
        let room = (limit + 1 - out.len()) as u64;
        let read = (&mut decoder).take(room).read_to_end(&mut out);
        if let Err(e) = read {
            if cut && !out.is_empty() {
                break;
            }
            return Err(bad(format!("the compressed file is damaged: {e}")));
        }
        // A frame that gave nothing and moved nothing would loop for ever.
        if (out.len(), source.len()) == before {
            break;
        }
    }
    if out.is_empty() {
        return Err(bad("the compressed file is damaged"));
    }
    Ok(out)
}

/// One block of the file: a header and the bytes after it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Block {
    pub code: [u8; 4],
    /// Index into the DNA of the struct the block holds (meaningless for raw data).
    pub sdna: u32,
    /// The address the data had when Blender wrote the file.
    pub old: u64,
    pub start: usize,
    pub len: usize,
    /// The block of an object (or other ID) this block belongs to: the one that comes before it.
    /// Blender frees and reuses the memory of the structures it writes, so an address means one
    /// block only among the blocks of the same group.
    pub group: u32,
}

/// A parsed `.blend`: the bytes, how to read them and where every block is.
pub(crate) struct File<'a> {
    pub data: &'a [u8],
    pub le: bool,
    /// Size of a pointer in the file: 4 or 8.
    pub ptr_size: usize,
    /// The Blender version of the writer, `280` for 2.80 and `500` for 5.0.
    pub version: u32,
    pub blocks: Vec<Block>,
    pub dna: Dna,
    /// `(address, block index)` of every block that is not plain data, sorted by address.
    by_address: Vec<(u64, u32)>,
    /// `(group, address, block index)` of the plain data blocks, sorted.
    by_group: Vec<(u32, u64, u32)>,
}

fn digits(b: &[u8]) -> Option<u32> {
    b.iter().try_fold(0u32, |n, &c| {
        c.is_ascii_digit().then(|| n * 10 + u32::from(c - b'0'))
    })
}

/// What the first bytes of the file say about how to read the rest.
pub(crate) struct Header {
    pub le: bool,
    pub ptr_size: usize,
    pub version: u32,
    /// Where the first block header is.
    body: usize,
    /// Size of a block header.
    block_header: usize,
    /// The block headers of Blender 5.0 and later.
    large: bool,
}

impl Header {
    pub fn parse(data: &[u8]) -> Result<Self, ModelError> {
        if data.len() < 12 || &data[..7] != b"BLENDER" {
            return Err(ModelError::Unsupported("this 3D file format".into()));
        }
        if let Some(size) = digits(&data[7..9]) {
            // The header of Blender 5.0: `BLENDER17-01v0500`.
            let size = size as usize;
            if !(17..=64).contains(&size) || data.len() < size || data[9] != b'-' {
                return Err(bad("the header is damaged"));
            }
            let format = digits(&data[10..12]).ok_or_else(|| bad("the header is damaged"))?;
            if format != 1 {
                return Err(ModelError::Unsupported(
                    "this version of the Blender file format".into(),
                ));
            }
            let le = match data[12] {
                b'v' => true,
                b'V' => false,
                _ => return Err(bad("the header is damaged")),
            };
            let version = digits(&data[13..17]).ok_or_else(|| bad("the header is damaged"))?;
            return Ok(Self {
                le,
                ptr_size: 8,
                version,
                body: size,
                block_header: 32,
                large: true,
            });
        }
        let ptr_size = match data[7] {
            b'_' => 4,
            b'-' => 8,
            _ => return Err(bad("the header is damaged")),
        };
        let le = match data[8] {
            b'v' => true,
            b'V' => false,
            _ => return Err(bad("the header is damaged")),
        };
        let version = digits(&data[9..12]).ok_or_else(|| bad("the header is damaged"))?;
        Ok(Self {
            le,
            ptr_size,
            version,
            body: 12,
            block_header: if ptr_size == 8 { 24 } else { 20 },
            large: false,
        })
    }
}

impl<'a> File<'a> {
    /// Reads the header, the block table and the DNA.
    pub fn parse(data: &'a [u8]) -> Result<Self, ModelError> {
        Self::parse_within(data, MAX_BLOCKS)
    }

    /// [`parse`](Self::parse) for a file of at most `max_blocks` blocks.
    pub fn parse_within(data: &'a [u8], max_blocks: usize) -> Result<Self, ModelError> {
        let h = Header::parse(data)?;
        let (le, ptr_size, version) = (h.le, h.ptr_size, h.version);
        let blocks = read_blocks(data, &h, false, max_blocks)?;
        let dna_block = blocks
            .iter()
            .find(|b| &b.code == b"DNA1")
            .ok_or_else(|| bad("the file has no structure table"))?;
        let dna = Dna::parse(
            &data[dna_block.start..dna_block.start + dna_block.len],
            le,
            ptr_size,
        )?;
        let mut by_address: Vec<(u64, u32)> = Vec::new();
        let mut by_group: Vec<(u32, u64, u32)> = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            if b.old == 0 || b.len == 0 {
                continue;
            }
            if b.code == *b"DATA" {
                by_group.push((b.group, b.old, i as u32));
            } else {
                by_address.push((b.old, i as u32));
            }
        }
        by_address.sort_unstable();
        by_address.dedup_by_key(|e| e.0);
        by_group.sort_unstable();
        by_group.dedup_by_key(|e| (e.0, e.1));
        Ok(Self {
            data,
            le,
            ptr_size,
            version,
            blocks,
            dna,
            by_address,
            by_group,
        })
    }

    pub fn block_bytes(&self, b: &Block) -> &'a [u8] {
        &self.data[b.start..b.start + b.len]
    }

    /// The first block with this code (`b"GLOB"`, or `b"SC\0\0"` for a scene).
    pub fn block_by_code(&self, code: &[u8; 4]) -> Option<&Block> {
        self.blocks.iter().find(|b| &b.code == code)
    }

    /// The block holding address `addr` for a structure of `group`, and the offset of `addr` in it.
    fn locate(&self, addr: u64, group: u32) -> Option<(&Block, usize)> {
        if addr == 0 {
            return None;
        }
        let inside = |index: u32, start: u64| {
            let block = &self.blocks[index as usize];
            let offset = usize::try_from(addr - start).ok()?;
            (offset < block.len).then_some((block, offset))
        };
        let at = self
            .by_group
            .partition_point(|&(g, a, _)| (g, a) <= (group, addr));
        if let Some(&(g, start, index)) = at.checked_sub(1).and_then(|i| self.by_group.get(i))
            && g == group
            && let Some(found) = inside(index, start)
        {
            return Some(found);
        }
        let at = self.by_address.partition_point(|&(a, _)| a <= addr);
        let &(start, index) = self.by_address.get(at.checked_sub(1)?)?;
        inside(index, start)
    }

    /// The bytes from `addr` to the end of its block.
    pub fn bytes_at(&self, addr: u64, group: u32) -> Option<&'a [u8]> {
        let (block, offset) = self.locate(addr, group)?;
        Some(&self.block_bytes(block)[offset..])
    }

    /// The structure `addr` points at (typed by the block's DNA index).
    pub fn rec(&self, addr: u64, group: u32) -> Option<Rec<'_, 'a>> {
        let (block, offset) = self.locate(addr, group)?;
        let st = block.sdna as usize;
        let size = self.dna.structs.get(st)?.size;
        let data = &self.block_bytes(block)[offset..];
        (size > 0 && data.len() >= size).then_some(Rec {
            file: self,
            data,
            st,
            group: block.group,
        })
    }

    /// The structure of a given name at `addr` (a block of another type gives `None`).
    pub fn rec_of(&self, addr: u64, group: u32, name: &str) -> Option<Rec<'_, 'a>> {
        let rec = self.rec(addr, group)?;
        (self.dna.structs[rec.st].name == name).then_some(rec)
    }

    /// The block of an ID (an object, a mesh, a material) at an address of the whole file.
    pub fn id_rec(&self, addr: u64, name: &str) -> Option<Rec<'_, 'a>> {
        self.rec_of(addr, NO_GROUP, name)
    }

    /// The structure that is the whole of a block (the first block with `code`).
    pub fn block_rec(&self, code: &[u8; 4], name: &str) -> Option<Rec<'_, 'a>> {
        let b = self.block_by_code(code)?;
        let st = b.sdna as usize;
        (self.dna.structs.get(st)?.name == name).then_some(Rec {
            file: self,
            data: self.block_bytes(b),
            st,
            group: b.group,
        })
    }

    pub fn read_ptr(&self, bytes: &[u8]) -> u64 {
        match (self.ptr_size, bytes.get(..self.ptr_size)) {
            (8, Some(b)) => {
                let b: [u8; 8] = b.try_into().unwrap_or_default();
                if self.le {
                    u64::from_le_bytes(b)
                } else {
                    u64::from_be_bytes(b)
                }
            }
            (4, Some(b)) => {
                let b: [u8; 4] = b.try_into().unwrap_or_default();
                u64::from(if self.le {
                    u32::from_le_bytes(b)
                } else {
                    u32::from_be_bytes(b)
                })
            }
            _ => 0,
        }
    }

    /// The elements of a linked list from its first pointer. Every element starts with its `next`
    /// pointer. A list that loops, or runs into nothing, stops there.
    pub fn list(&self, first: u64, group: u32) -> Vec<Rec<'_, 'a>> {
        self.list_addr(first, group)
            .into_iter()
            .map(|e| e.1)
            .collect()
    }

    /// Like [`list`](Self::list), with the address of each element.
    pub fn list_addr(&self, first: u64, group: u32) -> Vec<(u64, Rec<'_, 'a>)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut at = first;
        while let Some(rec) = self.rec(at, group) {
            if !seen.insert(at) || out.len() > self.blocks.len() {
                break;
            }
            let next = self.read_ptr(rec.data);
            out.push((at, rec));
            at = next;
        }
        out
    }
}

/// The blocks of the file in order. With `lenient` a cut file gives the blocks before the cut
/// instead of an error.
fn read_blocks(
    data: &[u8],
    h: &Header,
    lenient: bool,
    max_blocks: usize,
) -> Result<Vec<Block>, ModelError> {
    let (le, ptr_size, header) = (h.le, h.ptr_size, h.block_header);
    let int = |at: usize| -> Option<i64> {
        let b: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
        Some(i64::from(if le {
            i32::from_le_bytes(b)
        } else {
            i32::from_be_bytes(b)
        }))
    };
    let wide = |at: usize| -> Option<u64> {
        let b: [u8; 8] = data.get(at..at + 8)?.try_into().ok()?;
        Some(if le {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
    };
    let mut blocks = Vec::new();
    let mut group = 0u32;
    let mut pos = h.body;
    loop {
        if pos + header > data.len() {
            if lenient {
                break;
            }
            return Err(bad("the file ends inside a block header"));
        }
        let code: [u8; 4] = data[pos..pos + 4].try_into().unwrap_or_default();
        let (sdna, old, len) = if h.large {
            (
                int(pos + 4),
                wide(pos + 8),
                wide(pos + 16).map(|l| l as i64),
            )
        } else {
            let old = if ptr_size == 8 {
                wide(pos + 8)
            } else {
                int(pos + 8).map(|v| v as u32 as u64)
            };
            (int(pos + 8 + ptr_size), old, int(pos + 4))
        };
        let (Some(sdna), Some(old), Some(len)) = (sdna, old, len) else {
            return Err(bad("the file ends inside a block header"));
        };
        let start = pos + header;
        if code == *b"ENDB" {
            break;
        }
        let len = usize::try_from(len).map_err(|_| bad("a block has a negative size"))?;
        if len > data.len() - start {
            if lenient {
                break;
            }
            return Err(bad("the file ends inside a block"));
        }
        if blocks.len() >= max_blocks {
            return Err(bad("the file has too many blocks"));
        }
        if code != *b"DATA" {
            group = blocks.len() as u32;
        }
        blocks.push(Block {
            code,
            sdna: u32::try_from(sdna).unwrap_or(u32::MAX),
            old,
            start,
            len,
            group,
        });
        pos = start + len;
    }
    Ok(blocks)
}

/// The data of the first block with this code, without reading the structure table (for a file
/// that is only the start of the real one).
pub(crate) fn first_block<'a>(
    data: &'a [u8],
    code: &[u8; 4],
) -> Result<Option<(&'a [u8], bool)>, ModelError> {
    let h = Header::parse(data)?;
    let blocks = read_blocks(data, &h, true, MAX_BLOCKS)?;
    Ok(blocks
        .iter()
        .find(|b| &b.code == code)
        .map(|b| (&data[b.start..b.start + b.len], h.le)))
}

/// A structure in the file: a view of its bytes with its DNA type, read by field name.
#[derive(Clone, Copy)]
pub(crate) struct Rec<'f, 'a> {
    pub file: &'f File<'a>,
    /// From the start of the structure to the end of its block.
    pub data: &'a [u8],
    /// Index into the DNA.
    pub st: usize,
    /// The group of the block the structure is in.
    pub group: u32,
}

impl<'f, 'a> Rec<'f, 'a> {
    pub fn type_name(&self) -> &'f str {
        &self.file.dna.structs[self.st].name
    }

    pub fn field(&self, name: &str) -> Option<&'f Field> {
        self.file.dna.structs[self.st]
            .fields
            .iter()
            .find(|f| f.name == name)
    }

    /// The bytes of a field (empty when the structure does not have it or the block is too short).
    pub fn raw(&self, name: &str) -> &'a [u8] {
        self.field(name)
            .and_then(|f| self.data.get(f.offset..f.offset + f.size))
            .unwrap_or(&[])
    }

    pub fn i32(&self, name: &str) -> Option<i32> {
        let b: [u8; 4] = self.raw(name).get(..4)?.try_into().ok()?;
        Some(if self.file.le {
            i32::from_le_bytes(b)
        } else {
            i32::from_be_bytes(b)
        })
    }

    pub fn i16(&self, name: &str) -> Option<i16> {
        let b: [u8; 2] = self.raw(name).get(..2)?.try_into().ok()?;
        Some(if self.file.le {
            i16::from_le_bytes(b)
        } else {
            i16::from_be_bytes(b)
        })
    }

    /// A `char` or `uchar` field.
    pub fn u8(&self, name: &str) -> Option<u8> {
        self.raw(name).first().copied()
    }

    /// Any integer field up to 32 bits wide, `0` when the field is missing.
    pub fn int(&self, name: &str) -> i64 {
        match self.raw(name).len() {
            1 => self.u8(name).map_or(0, i64::from),
            2 => self.i16(name).map_or(0, i64::from),
            _ => self.i32(name).map_or(0, i64::from),
        }
    }

    pub fn f32(&self, name: &str) -> Option<f32> {
        self.f32s::<1>(name).map(|[v]| v)
    }

    pub fn f32s<const N: usize>(&self, name: &str) -> Option<[f32; N]> {
        let raw = self.raw(name);
        if raw.len() < 4 * N {
            return None;
        }
        Some(std::array::from_fn(|i| {
            let b: [u8; 4] = raw[4 * i..4 * i + 4].try_into().unwrap_or_default();
            if self.file.le {
                f32::from_le_bytes(b)
            } else {
                f32::from_be_bytes(b)
            }
        }))
    }

    /// The address in a pointer field (0 when missing).
    pub fn ptr(&self, name: &str) -> u64 {
        self.file.read_ptr(self.raw(name))
    }

    /// The structure a pointer field points at.
    pub fn target(&self, name: &str) -> Option<Rec<'f, 'a>> {
        self.file.rec(self.ptr(name), self.group)
    }

    /// The structure a pointer field points at, when it is one of this type.
    pub fn target_of(&self, name: &str, type_name: &str) -> Option<Rec<'f, 'a>> {
        self.file.rec_of(self.ptr(name), self.group, type_name)
    }

    /// The bytes a pointer field points at, to the end of their block.
    pub fn bytes(&self, name: &str) -> Option<&'a [u8]> {
        self.file.bytes_at(self.ptr(name), self.group)
    }

    /// The text of a `char` array, up to its first NUL.
    pub fn string(&self, name: &str) -> String {
        c_string(self.raw(name))
    }

    /// A structure stored inside this one.
    pub fn sub(&self, name: &str) -> Option<Rec<'f, 'a>> {
        let field = self.field(name)?;
        let st = field.struct_index?;
        let data = self.data.get(field.offset..)?;
        (data.len() >= field.size).then_some(Rec {
            file: self.file,
            data,
            st,
            group: self.group,
        })
    }

    /// The elements of a `ListBase` field.
    pub fn list(&self, name: &str) -> Vec<Rec<'f, 'a>> {
        self.file
            .list(self.file.read_ptr(self.raw(name)), self.group)
    }

    /// The elements of a `ListBase` field with their addresses.
    pub fn list_addr(&self, name: &str) -> Vec<(u64, Rec<'f, 'a>)> {
        self.file
            .list_addr(self.file.read_ptr(self.raw(name)), self.group)
    }

    /// The text a `char *` field points at.
    pub fn pointed_string(&self, name: &str) -> Option<String> {
        Some(c_string(self.bytes(name)?))
    }
}

/// Text up to the first NUL, damaged UTF-8 replaced.
pub(crate) fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end.min(4096)]).into_owned()
}
