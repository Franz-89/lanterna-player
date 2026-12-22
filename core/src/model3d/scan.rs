//! Byte-level scanning for the text formats: tokens and numbers without allocating strings. OBJ,
//! MTL, PLY and ASCII STL all read their numbers here.

/// True for the bytes that separate tokens.
pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C)
}

const POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// A read position in a byte slice: words, numbers and the rest of the text.
#[derive(Clone, Copy)]
pub(crate) struct Cursor<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Self { b, i: 0 }
    }

    /// Offset of the next unread byte.
    pub fn position(&self) -> usize {
        self.i
    }

    /// The byte `n` places after the next one.
    pub fn byte_at(&self, n: usize) -> Option<u8> {
        self.b.get(self.i + n).copied()
    }

    /// Moves `n` bytes forward (not past the end).
    pub fn advance(&mut self, n: usize) {
        self.i = (self.i + n).min(self.b.len());
    }

    /// The unread text, whitespace included.
    pub fn remaining(&self) -> &'a [u8] {
        &self.b[self.i..]
    }

    pub fn skip_ws(&mut self) {
        while self.i < self.b.len() && is_space(self.b[self.i]) {
            self.i += 1;
        }
    }

    pub fn at_end(&mut self) -> bool {
        self.skip_ws();
        self.i >= self.b.len()
    }

    pub fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    /// Next byte if it is `c`.
    pub fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    /// The next whitespace-separated word; empty at the end.
    pub fn word(&mut self) -> &'a [u8] {
        self.skip_ws();
        let start = self.i;
        while self.i < self.b.len() && !is_space(self.b[self.i]) {
            self.i += 1;
        }
        &self.b[start..self.i]
    }

    /// The rest of the text without surrounding whitespace.
    pub fn rest(&mut self) -> &'a [u8] {
        self.skip_ws();
        let mut end = self.b.len();
        while end > self.i && is_space(self.b[end - 1]) {
            end -= 1;
        }
        let out = &self.b[self.i..end];
        self.i = self.b.len();
        out
    }

    /// True when the cursor is at whitespace or the end (a token boundary).
    pub fn at_boundary(&self) -> bool {
        self.i >= self.b.len() || is_space(self.b[self.i])
    }

    pub fn int(&mut self) -> Option<i32> {
        self.skip_ws();
        self.int_here()
    }

    /// An integer at the cursor, without skipping whitespace first.
    pub fn int_here(&mut self) -> Option<i32> {
        let b = self.b;
        let mut i = self.i;
        let neg = match b.get(i) {
            Some(b'-') => {
                i += 1;
                true
            }
            Some(b'+') => {
                i += 1;
                false
            }
            _ => false,
        };
        let start = i;
        let mut v: i64 = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            v = v * 10 + i64::from(b[i] - b'0');
            if v > i64::from(i32::MAX) {
                return None;
            }
            i += 1;
        }
        if i == start {
            return None;
        }
        self.i = i;
        Some(if neg { -(v as i32) } else { v as i32 })
    }

    /// A decimal float: up to 19 significant digits are read into an integer and scaled by an
    /// exact power of ten in `f64`, so the result can differ from `str::parse` in the last bit of
    /// an `f32` for rare inputs. Other forms (`inf`, `nan`, huge exponents) use `str::parse`.
    pub fn float(&mut self) -> Option<f32> {
        self.skip_ws();
        let b = self.b;
        let token_start = self.i;
        let mut i = self.i;
        let neg = match b.get(i) {
            Some(b'-') => {
                i += 1;
                true
            }
            Some(b'+') => {
                i += 1;
                false
            }
            _ => false,
        };
        let mut mant: u64 = 0;
        let mut digits = 0u32;
        let mut exp: i32 = 0;
        let mut any = false;
        while i < b.len() && b[i].is_ascii_digit() {
            any = true;
            if digits < 19 {
                mant = mant * 10 + u64::from(b[i] - b'0');
                if mant != 0 {
                    digits += 1;
                }
            } else {
                exp += 1;
            }
            i += 1;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                any = true;
                if digits < 19 {
                    mant = mant * 10 + u64::from(b[i] - b'0');
                    if mant != 0 {
                        digits += 1;
                    }
                    exp -= 1;
                }
                i += 1;
            }
        }
        if any && i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            let eneg = match b.get(j) {
                Some(b'-') => {
                    j += 1;
                    true
                }
                Some(b'+') => {
                    j += 1;
                    false
                }
                _ => false,
            };
            let start = j;
            let mut e: i32 = 0;
            while j < b.len() && b[j].is_ascii_digit() {
                e = (e * 10 + i32::from(b[j] - b'0')).min(100_000);
                j += 1;
            }
            if j > start {
                exp += if eneg { -e } else { e };
                i = j;
            }
        }
        self.i = i;
        if any && self.at_boundary() && (-22..=22).contains(&exp) {
            let m = mant as f64;
            let v = match exp {
                0 => m,
                e if e < 0 => m / POW10[(-e) as usize],
                e => m * POW10[e as usize],
            } as f32;
            return Some(if neg { -v } else { v });
        }
        // Rare forms: the whole token through the standard parser.
        self.i = token_start;
        let token = self.word();
        std::str::from_utf8(token).ok()?.parse().ok()
    }
}

/// Whitespace-separated tokens of a byte slice.
pub(crate) struct Tokens<'a> {
    cursor: Cursor<'a>,
}

impl<'a> Tokens<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            cursor: Cursor::new(data),
        }
    }

    /// Offset of the next unread byte.
    pub fn position(&self) -> usize {
        self.cursor.position()
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        Some(self.cursor.word()).filter(|w| !w.is_empty())
    }
}

/// 1-based line number of a byte offset. It scans the text, so call it only to build an error.
pub(crate) fn line_of(data: &[u8], offset: usize) -> usize {
    1 + data[..offset.min(data.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

/// A whole token as `f32`.
pub(crate) fn parse_f32(token: &[u8]) -> Option<f32> {
    Cursor::new(token).float()
}

pub(crate) fn parse_f64(token: &[u8]) -> Option<f64> {
    std::str::from_utf8(token).ok()?.parse().ok()
}

/// A decimal integer with an optional sign.
pub(crate) fn parse_i64(token: &[u8]) -> Option<i64> {
    let (neg, digits) = match token.first()? {
        b'-' => (true, &token[1..]),
        b'+' => (false, &token[1..]),
        _ => (false, token),
    };
    if digits.is_empty() || digits.len() > 18 {
        return None;
    }
    let mut v: i64 = 0;
    for &d in digits {
        if !d.is_ascii_digit() {
            return None;
        }
        v = v * 10 + i64::from(d - b'0');
    }
    Some(if neg { -v } else { v })
}

#[cfg(test)]
mod tests;
