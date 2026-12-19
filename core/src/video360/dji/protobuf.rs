//! Protobuf wire format.

/// One field value. Groups (wire types 3 and 4) are not supported and end the message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Value<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl Value<'_> {
    /// A number: a float (`fixed32`) or an integer (`varint`).
    pub(super) fn number(&self) -> Option<f64> {
        match *self {
            Value::Fixed32(b) => Some(f64::from(f32::from_bits(b))),
            Value::Varint(v) => Some(v as f64),
            _ => None,
        }
    }
}

/// The fields of a message in order. A damaged or truncated message ends the iteration at the
/// damaged field: what came before it is still delivered, and nothing can panic.
pub(super) struct Fields<'a> {
    buf: &'a [u8],
    pos: usize,
}

pub(super) fn fields(buf: &[u8]) -> Fields<'_> {
    Fields { buf, pos: 0 }
}

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = *self.buf.get(self.pos)?;
            self.pos += 1;
            v |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let buf: &'a [u8] = self.buf;
        let end = self.pos.checked_add(n).filter(|&e| e <= buf.len())?;
        let s = &buf[self.pos..end];
        self.pos = end;
        Some(s)
    }

    fn next_field(&mut self) -> Option<(u32, Value<'a>)> {
        let tag = self.varint()?;
        let number = u32::try_from(tag >> 3).ok().filter(|&n| n > 0)?;
        let value = match tag & 7 {
            0 => Value::Varint(self.varint()?),
            1 => Value::Fixed64(u64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(n)?)
            }
            5 => Value::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
            _ => return None,
        };
        Some((number, value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let field = self.next_field();
        if field.is_none() {
            self.pos = self.buf.len();
        }
        field
    }
}

/// The first field `number` of `buf`.
pub(super) fn first(buf: &[u8], number: u32) -> Option<Value<'_>> {
    fields(buf).find(|&(n, _)| n == number).map(|(_, v)| v)
}

/// The first length-delimited field `number` of `buf`.
pub(super) fn message(buf: &[u8], number: u32) -> Option<&[u8]> {
    fields(buf).find_map(|(n, v)| match v {
        Value::Bytes(b) if n == number => Some(b),
        _ => None,
    })
}
