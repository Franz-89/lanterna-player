//! The two codings the crate file uses for its numbers: LZ4 blocks (in the framing of the format's
//! fast compression) and the delta-and-width coding of integer arrays. Both decoders are written
//! for untrusted input: every length is checked and the output never passes its limit.

/// Decodes one LZ4 block, appending to `out`, which never grows past `limit` bytes in total.
fn lz4_block(src: &[u8], out: &mut Vec<u8>, limit: usize) -> Option<()> {
    let mut i = 0usize;
    let length = |i: &mut usize, mut n: usize| -> Option<usize> {
        if n == 15 {
            loop {
                let b = *src.get(*i)?;
                *i += 1;
                n = n.checked_add(usize::from(b))?;
                if b != 255 {
                    break;
                }
            }
        }
        Some(n)
    };
    while i < src.len() {
        let token = src[i];
        i += 1;
        let literals = length(&mut i, usize::from(token >> 4))?;
        let end = i.checked_add(literals)?;
        if out.len().checked_add(literals)? > limit {
            return None;
        }
        out.extend_from_slice(src.get(i..end)?);
        i = end;
        if i == src.len() {
            break;
        }
        let offset = usize::from(u16::from_le_bytes([*src.get(i)?, *src.get(i + 1)?]));
        i += 2;
        if offset == 0 || offset > out.len() {
            return None;
        }
        let matched = length(&mut i, usize::from(token & 15))?.checked_add(4)?;
        if out.len().checked_add(matched)? > limit {
            return None;
        }
        let start = out.len() - offset;
        let mut left = matched;
        // A match that overlaps its own output repeats the last `offset` bytes; copying in
        // growing pieces keeps it fast.
        while left > 0 {
            let piece = left.min(out.len() - start);
            out.extend_from_within(start..start + piece);
            left -= piece;
        }
    }
    Some(())
}

/// Decompresses a buffer of the format's fast compression: a chunk count byte, then one block (count
/// 0) or that many `i32 size, block` chunks. At most `limit` bytes come out.
pub(super) fn decompress(src: &[u8], limit: usize) -> Option<Vec<u8>> {
    let (&chunks, rest) = src.split_first()?;
    let mut out = Vec::new();
    if chunks == 0 {
        out.reserve(limit.min(rest.len().saturating_mul(64)));
        lz4_block(rest, &mut out, limit)?;
        return Some(out);
    }
    let mut at = 0usize;
    for _ in 0..chunks {
        let size = i32::from_le_bytes(rest.get(at..at + 4)?.try_into().ok()?);
        at += 4;
        let end = at.checked_add(usize::try_from(size).ok()?)?;
        lz4_block(rest.get(at..end)?, &mut out, limit)?;
        at = end;
    }
    Some(out)
}

macro_rules! integer_decoder {
    ($name:ident, $t:ty, $small:ty, $medium:ty, $large:ty) => {
        /// Decodes `n` integers of the delta coding: the most common delta, two bits per value
        /// saying common, small, medium or large, then the widths that were chosen.
        pub(super) fn $name(packed: &[u8], n: usize) -> Option<Vec<$t>> {
            const W: usize = size_of::<$t>();
            // A value takes a quarter of a byte at the least, and the compression of blocks
            // does not go past 255 to 1: more values than that cannot be in `packed`.
            if n > packed.len().saturating_mul(1020) {
                return None;
            }
            let codes = n.div_ceil(4);
            let bound = W.checked_add(codes)?.checked_add(n.checked_mul(W)?)?;
            let raw = decompress(packed, bound)?;
            let common = <$t>::from_le_bytes(raw.get(..W)?.try_into().ok()?);
            let codes = raw.get(W..W + codes)?;
            let mut rest = &raw[W + codes.len()..];
            let mut out: Vec<$t> = Vec::with_capacity(n);
            let mut prev: $t = 0;
            let mut take = |size: usize| -> Option<&[u8]> {
                let (head, tail) = rest.split_at_checked(size)?;
                rest = tail;
                Some(head)
            };
            for i in 0..n {
                let delta: $t = match (codes[i / 4] >> ((i % 4) * 2)) & 3 {
                    0 => common,
                    1 => <$small>::from_le_bytes(take(size_of::<$small>())?.try_into().ok()?) as $t,
                    2 => {
                        <$medium>::from_le_bytes(take(size_of::<$medium>())?.try_into().ok()?) as $t
                    }
                    _ => <$large>::from_le_bytes(take(size_of::<$large>())?.try_into().ok()?) as $t,
                };
                prev = prev.wrapping_add(delta);
                out.push(prev);
            }
            Some(out)
        }
    };
}

integer_decoder!(ints32, i32, i8, i16, i32);
integer_decoder!(ints64, i64, i16, i32, i64);
