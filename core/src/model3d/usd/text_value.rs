//! The values of the text format: numbers, strings, asset paths, tuples and lists, read straight
//! into the vectors a value is made of. A number array allocates nothing per element.

use super::layer::{ListOp, Reference, Value};
use super::text::Parser;

/// Most values one array of a text layer may have (floats count each component).
const MAX_ELEMENTS: usize = 1 << 26;

/// How a type name of an attribute is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    Bool,
    Int,
    Long,
    /// Floats per element (quaternions have 4, matrices 4, 9 or 16).
    Float(u8),
    Text,
    Other,
}

/// The shape of a value from its type name without the brackets, as `float3` or `texCoord2f`.
pub(super) fn shape_of(name: &str) -> Shape {
    match name {
        "bool" => return Shape::Bool,
        "int" | "uint" | "uchar" => return Shape::Int,
        "int64" | "uint64" => return Shape::Long,
        "float" | "double" | "half" | "timecode" => return Shape::Float(1),
        "token" | "string" | "asset" => return Shape::Text,
        "matrix2d" => return Shape::Float(4),
        "matrix3d" => return Shape::Float(9),
        "matrix4d" | "frame4d" => return Shape::Float(16),
        "quatf" | "quatd" | "quath" => return Shape::Float(4),
        _ => {}
    }
    let digit = name.bytes().find(|b| matches!(b, b'2' | b'3' | b'4'));
    let floats = [
        "float", "double", "half", "point", "normal", "vector", "color", "texCoord",
    ];
    match digit {
        Some(d) if floats.iter().any(|f| name.starts_with(f)) => Shape::Float(d - b'0'),
        _ => Shape::Other,
    }
}

impl Parser<'_> {
    /// A number: the value as `f64` and whether it was written as an integer.
    pub(super) fn number(&mut self) -> Option<f64> {
        self.ws();
        let b = self.b;
        let start = self.i;
        let mut i = start;
        let neg = b.get(i) == Some(&b'-');
        if neg || b.get(i) == Some(&b'+') {
            i += 1;
        }
        let (mut mant, mut digits, mut exp, mut any) = (0u64, 0u32, 0i32, false);
        while let Some(&c) = b.get(i).filter(|c| c.is_ascii_digit()) {
            any = true;
            if digits < 19 {
                mant = mant * 10 + u64::from(c - b'0');
                digits += u32::from(mant != 0);
            } else {
                exp += 1;
            }
            i += 1;
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            while let Some(&c) = b.get(i).filter(|c| c.is_ascii_digit()) {
                any = true;
                if digits < 19 {
                    mant = mant * 10 + u64::from(c - b'0');
                    digits += u32::from(mant != 0);
                    exp -= 1;
                }
                i += 1;
            }
        }
        if any && matches!(b.get(i), Some(b'e' | b'E')) {
            let mut j = i + 1;
            let eneg = b.get(j) == Some(&b'-');
            if eneg || b.get(j) == Some(&b'+') {
                j += 1;
            }
            let digits_from = j;
            let mut e = 0i32;
            while let Some(&c) = b.get(j).filter(|c| c.is_ascii_digit()) {
                e = (e * 10 + i32::from(c - b'0')).min(100_000);
                j += 1;
            }
            if j > digits_from {
                exp += if eneg { -e } else { e };
                i = j;
            }
        }
        if any {
            self.i = i;
            if (-22..=22).contains(&exp) {
                const POW: [f64; 23] = [
                    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14,
                    1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
                ];
                let m = mant as f64;
                let v = if exp < 0 {
                    m / POW[(-exp) as usize]
                } else {
                    m * POW[exp as usize]
                };
                return Some(if neg { -v } else { v });
            }
            return std::str::from_utf8(&b[start..i]).ok()?.parse().ok();
        }
        // inf, -inf, nan
        let word = self.word();
        match word.trim_start_matches(['-', '+']) {
            "inf" | "infinity" => Some(if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }),
            "nan" => Some(f64::NAN),
            _ => None,
        }
    }

    /// An identifier-like word (letters, digits, `_`, `:`, `-`, `.`), possibly empty.
    pub(super) fn word(&mut self) -> &str {
        self.ws();
        let start = self.i;
        while self.b.get(self.i).is_some_and(|c| {
            c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'-' | b'.' | b'+')
        }) {
            self.i += 1;
        }
        std::str::from_utf8(&self.b[start..self.i]).unwrap_or("")
    }

    /// A quoted string, single or triple quoted, with escapes.
    pub(super) fn string(&mut self) -> Option<String> {
        self.ws();
        let q = *self.b.get(self.i).filter(|c| matches!(c, b'"' | b'\''))?;
        let triple = self.b.get(self.i + 1) == Some(&q) && self.b.get(self.i + 2) == Some(&q);
        self.i += if triple { 3 } else { 1 };
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            if c == b'\\' {
                let e = *self.b.get(self.i)?;
                self.i += 1;
                out.push(match e {
                    b'n' => b'\n',
                    b't' => b'\t',
                    b'r' => b'\r',
                    other => other,
                });
            } else if c == q {
                if !triple {
                    break;
                }
                if self.b.get(self.i) == Some(&q) && self.b.get(self.i + 1) == Some(&q) {
                    self.i += 2;
                    break;
                }
                out.push(c);
            } else {
                out.push(c);
            }
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }

    /// An asset path, `@name@` or `@@@name@@@`.
    pub(super) fn asset(&mut self) -> Option<String> {
        self.ws();
        if self.b.get(self.i) != Some(&b'@') {
            return None;
        }
        let triple = self.b[self.i..].starts_with(b"@@@");
        let fence: &[u8] = if triple { b"@@@" } else { b"@" };
        self.i += fence.len();
        let start = self.i;
        let end = self.b[start..]
            .windows(fence.len())
            .position(|w| w == fence)?;
        self.i = start + end + fence.len();
        Some(String::from_utf8_lossy(&self.b[start..start + end]).into_owned())
    }

    /// A scene path, `</A/B.prop>`.
    pub(super) fn path(&mut self) -> Option<String> {
        self.ws();
        if self.b.get(self.i) != Some(&b'<') {
            return None;
        }
        let start = self.i + 1;
        let end = self.b[start..].iter().position(|&c| c == b'>')?;
        self.i = start + end + 1;
        Some(String::from_utf8_lossy(&self.b[start..start + end]).into_owned())
    }

    /// True when `None` is next (and consumes it).
    pub(super) fn eat_none(&mut self) -> bool {
        self.ws();
        let b = &self.b[self.i..];
        if b.starts_with(b"None") && !b.get(4).is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.i += 4;
            true
        } else {
            false
        }
    }

    /// Skips one value of any kind: a nested bracket group, a string, a path, a word.
    pub(super) fn skip_value(&mut self) -> Option<()> {
        self.ws();
        match *self.b.get(self.i)? {
            b'"' | b'\'' => self.string().map(|_| ()),
            b'@' => self.asset().map(|_| ()),
            b'<' => self.path().map(|_| ()),
            b'(' | b'[' | b'{' => {
                let mut depth = 0usize;
                loop {
                    self.ws();
                    match *self.b.get(self.i)? {
                        b'(' | b'[' | b'{' => {
                            depth += 1;
                            self.i += 1;
                        }
                        b')' | b']' | b'}' => {
                            depth -= 1;
                            self.i += 1;
                            if depth == 0 {
                                return Some(());
                            }
                        }
                        b'"' | b'\'' => {
                            self.string()?;
                        }
                        b'@' => {
                            self.asset()?;
                        }
                        b'<' => {
                            self.path()?;
                        }
                        _ => self.i += 1,
                    }
                }
            }
            _ => {
                let start = self.i;
                while self.b.get(self.i).is_some_and(|c| {
                    !c.is_ascii_whitespace() && !matches!(c, b',' | b')' | b']' | b'}' | b';')
                }) {
                    self.i += 1;
                }
                (self.i > start).then_some(())
            }
        }
    }

    fn comma(&mut self) {
        self.ws();
        if self.b.get(self.i) == Some(&b',') {
            self.i += 1;
        }
    }

    /// `n` numbers in parentheses, `(x, y, z)`.
    fn tuple(&mut self, n: usize, out: &mut Vec<f32>) -> Option<()> {
        self.expect(b'(')?;
        for _ in 0..n {
            out.push(self.number()? as f32);
            self.comma();
        }
        self.expect(b')')
    }

    /// A tuple of tuples, a matrix; `rows * cols` numbers in order.
    fn flat_tuples(&mut self, n: usize, out: &mut Vec<f32>) -> Option<()> {
        self.expect(b'(')?;
        let rows = (n as f64).sqrt() as usize;
        for _ in 0..rows {
            self.tuple(rows, out)?;
            self.comma();
        }
        self.expect(b')')
    }

    fn element(&mut self, dim: u8, out: &mut Vec<f32>) -> Option<()> {
        match dim {
            1 => {
                out.push(self.number()? as f32);
                Some(())
            }
            4 | 9 | 16 if self.matrix => self.flat_tuples(dim as usize, out),
            d => self.tuple(d as usize, out),
        }
    }

    /// The value of an attribute with the given type name (`float3[]`, `token`, ...).
    pub(super) fn typed(&mut self, type_name: &str) -> Option<Value> {
        self.ws();
        if self.eat_none() {
            return Some(Value::Block);
        }
        let (base, array) = match type_name.strip_suffix("[]") {
            Some(b) => (b, true),
            None => (type_name, false),
        };
        let shape = shape_of(base);
        self.matrix = base.starts_with("matrix") || base.starts_with("frame");
        if array {
            self.expect(b'[')?;
            return match shape {
                Shape::Float(dim) => {
                    let mut out = Vec::new();
                    loop {
                        self.ws();
                        if self.eat(b']') {
                            break;
                        }
                        self.element(dim, &mut out)?;
                        if out.len() > MAX_ELEMENTS {
                            return None;
                        }
                        self.comma();
                    }
                    Some(Value::Fs(dim, out))
                }
                Shape::Int | Shape::Bool => {
                    let mut out = Vec::new();
                    loop {
                        self.ws();
                        if self.eat(b']') {
                            break;
                        }
                        out.push(self.int()? as i32);
                        if out.len() > MAX_ELEMENTS {
                            return None;
                        }
                        self.comma();
                    }
                    Some(Value::Is(out))
                }
                Shape::Long => {
                    let mut out = Vec::new();
                    loop {
                        self.ws();
                        if self.eat(b']') {
                            break;
                        }
                        out.push(self.int()?);
                        if out.len() > MAX_ELEMENTS {
                            return None;
                        }
                        self.comma();
                    }
                    Some(Value::Ls(out))
                }
                Shape::Text => {
                    let mut out = Vec::new();
                    loop {
                        self.ws();
                        if self.eat(b']') {
                            break;
                        }
                        out.push(self.text()?);
                        self.comma();
                    }
                    Some(Value::Ss(out))
                }
                Shape::Other => {
                    self.i -= 1;
                    self.skip_value()?;
                    Some(Value::Other)
                }
            };
        }
        match shape {
            Shape::Bool => {
                let w = self.word().to_string();
                Some(Value::Bool(w == "true" || w == "1"))
            }
            Shape::Int | Shape::Long => Some(Value::Int(self.int()?)),
            Shape::Float(1) => Some(Value::F(vec![self.number()?])),
            Shape::Float(dim) => {
                let mut v = Vec::new();
                self.element(dim, &mut v)?;
                Some(Value::F(v.into_iter().map(f64::from).collect()))
            }
            Shape::Text => Some(Value::S(self.text()?)),
            Shape::Other => {
                self.skip_value()?;
                Some(Value::Other)
            }
        }
    }

    /// A string, an asset path or a bare word.
    pub(super) fn text(&mut self) -> Option<String> {
        self.ws();
        match self.b.get(self.i)? {
            b'"' | b'\'' => self.string(),
            b'@' => self.asset(),
            b'<' => self.path(),
            _ => Some(self.word().to_string()).filter(|w| !w.is_empty()),
        }
    }

    pub(super) fn int(&mut self) -> Option<i64> {
        let v = self.number()?;
        Some(v as i64)
    }

    /// `[a, b]` or one item of a list; each item is read by `item`.
    pub(super) fn list<T>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        self.ws();
        let mut out = Vec::new();
        if self.eat(b'[') {
            loop {
                self.ws();
                if self.eat(b']') {
                    break;
                }
                out.push(item(self)?);
                if out.len() > MAX_ELEMENTS {
                    return None;
                }
                self.comma();
            }
        } else if !self.eat_none() {
            out.push(item(self)?);
        }
        Some(out)
    }

    /// A list of paths or strings.
    pub(super) fn text_list(&mut self) -> Option<Vec<String>> {
        self.list(|p| p.text())
    }

    /// A list of references, `@asset@</prim>` with optional layer offsets in parentheses.
    pub(super) fn reference_list(&mut self) -> Option<Vec<Reference>> {
        self.list(|p| {
            p.ws();
            let asset = if p.b.get(p.i) == Some(&b'@') {
                p.asset()?
            } else {
                String::new()
            };
            p.ws();
            let prim = if p.b.get(p.i) == Some(&b'<') {
                p.path()?
            } else {
                String::new()
            };
            p.ws();
            if p.b.get(p.i) == Some(&b'(') {
                p.skip_value()?;
            }
            Some(Reference { asset, prim })
        })
    }

    /// A list operation applied to `op` by its keyword (`prepend`, `append`, `add`, `delete`, or
    /// none for an explicit list).
    pub(super) fn merge_op<T: Clone + PartialEq>(op: &mut ListOp<T>, keyword: &str, items: Vec<T>) {
        match keyword {
            "prepend" => op.prepend.extend(items),
            "append" => op.append.extend(items),
            "add" => op.add.extend(items),
            "delete" => op.delete.extend(items),
            _ => op.explicit = Some(items),
        }
    }
}
