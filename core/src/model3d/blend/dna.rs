//! The DNA block: the description of every structure of the file (name, size, fields), written by
//! the Blender that saved it. Reading through it makes one reader work for every version, because
//! a field is found by name in the layout this very file has.

use std::collections::HashMap;

use super::super::error::ModelError;

fn bad() -> ModelError {
    ModelError::malformed("the structure table of the file is damaged")
}

/// One member of a structure.
#[derive(Debug)]
pub(crate) struct Field {
    /// The name without `*` and array dimensions.
    pub name: String,
    pub offset: usize,
    /// Bytes the member takes, all array elements together.
    pub size: usize,
    /// The structure a member of struct type has.
    pub struct_index: Option<usize>,
    /// A `char` array (a text buffer).
    pub char_array: bool,
}

#[derive(Debug)]
pub(crate) struct Struct {
    pub name: String,
    pub size: usize,
    pub fields: Vec<Field>,
}

#[derive(Debug, Default)]
pub(crate) struct Dna {
    pub structs: Vec<Struct>,
    by_name: HashMap<String, usize>,
}

/// A cursor over the block with checked reads.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    le: bool,
}

impl<'a> Reader<'a> {
    fn tag(&mut self, tag: &[u8; 4]) -> Result<(), ModelError> {
        if self.data.get(self.at..self.at + 4) != Some(tag) {
            return Err(bad());
        }
        self.at += 4;
        Ok(())
    }

    fn u32(&mut self) -> Result<u32, ModelError> {
        let b: [u8; 4] = self
            .data
            .get(self.at..self.at + 4)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(bad)?;
        self.at += 4;
        Ok(if self.le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    fn u16(&mut self) -> Result<u16, ModelError> {
        let b: [u8; 2] = self
            .data
            .get(self.at..self.at + 2)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(bad)?;
        self.at += 2;
        Ok(if self.le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    /// `count` NUL-terminated strings.
    fn strings(&mut self, count: usize) -> Result<Vec<&'a str>, ModelError> {
        // Every string takes at least its terminator.
        if count > self.data.len() - self.at {
            return Err(bad());
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let rest = &self.data[self.at..];
            let end = rest.iter().position(|&b| b == 0).ok_or_else(bad)?;
            out.push(std::str::from_utf8(&rest[..end]).map_err(|_| bad())?);
            self.at += end + 1;
        }
        Ok(out)
    }

    fn align4(&mut self) {
        self.at = (self.at + 3) & !3;
    }
}

/// `(*name)()` or `**name[3][4]` as the plain name, whether it is a pointer and how many elements
/// the dimensions make.
fn split_name(raw: &str) -> Option<(&str, bool, usize)> {
    let mut name = raw;
    let mut pointer = false;
    if let Some(inner) = name.strip_prefix("(*") {
        // A function pointer: `(*name)(args)`.
        name = inner.split(')').next()?;
        pointer = true;
    }
    let stars = name.len() - name.trim_start_matches('*').len();
    pointer |= stars > 0;
    name = &name[stars..];
    let (base, dims) = match name.find('[') {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    let mut count = 1usize;
    let mut rest = dims;
    while let Some(inner) = rest.strip_prefix('[') {
        let end = inner.find(']')?;
        let n: usize = inner[..end].parse().ok()?;
        count = count.checked_mul(n)?;
        rest = &inner[end + 1..];
    }
    rest.is_empty().then_some((base, pointer, count))
}

impl Dna {
    pub fn parse(block: &[u8], le: bool, ptr_size: usize) -> Result<Self, ModelError> {
        let mut r = Reader {
            data: block,
            at: 0,
            le,
        };
        r.tag(b"SDNA")?;
        r.tag(b"NAME")?;
        let n = r.u32()? as usize;
        let names = r.strings(n)?;
        r.align4();
        r.tag(b"TYPE")?;
        let n = r.u32()? as usize;
        let types = r.strings(n)?;
        r.align4();
        r.tag(b"TLEN")?;
        let mut lengths = Vec::with_capacity(types.len());
        for _ in 0..types.len() {
            lengths.push(usize::from(r.u16()?));
        }
        r.align4();
        r.tag(b"STRC")?;
        let n = r.u32()? as usize;
        // Every structure takes at least four bytes.
        if n > block.len() / 4 {
            return Err(bad());
        }
        let mut raw = Vec::with_capacity(n);
        for _ in 0..n {
            let ty = usize::from(r.u16()?);
            let count = usize::from(r.u16()?);
            if ty >= types.len() || count > (block.len() - r.at) / 4 {
                return Err(bad());
            }
            let mut fields = Vec::with_capacity(count);
            for _ in 0..count {
                let field_type = usize::from(r.u16()?);
                let field_name = usize::from(r.u16()?);
                if field_type >= types.len() || field_name >= names.len() {
                    return Err(bad());
                }
                fields.push((field_type, field_name));
            }
            raw.push((ty, fields));
        }
        let mut by_name = HashMap::new();
        for (i, (ty, _)) in raw.iter().enumerate() {
            by_name.entry(types[*ty].to_owned()).or_insert(i);
        }
        let mut structs = Vec::with_capacity(raw.len());
        for (ty, fields) in &raw {
            let size = lengths[*ty];
            let mut out = Vec::with_capacity(fields.len());
            let mut offset = 0usize;
            let mut sound = true;
            for &(field_type, field_name) in fields {
                let Some((name, pointer, count)) = split_name(names[field_name]) else {
                    sound = false;
                    break;
                };
                let each = if pointer {
                    ptr_size
                } else {
                    lengths[field_type]
                };
                let field_size = each.saturating_mul(count);
                out.push(Field {
                    name: name.to_owned(),
                    offset,
                    size: field_size,
                    struct_index: if pointer {
                        None
                    } else {
                        by_name.get(types[field_type]).copied()
                    },
                    char_array: !pointer && count > 1 && types[field_type] == "char",
                });
                offset = offset.saturating_add(field_size);
            }
            // A layout that does not add up to the declared size cannot be trusted: its structure
            // has no fields rather than wrong ones.
            if !sound || offset > size {
                out.clear();
            }
            structs.push(Struct {
                name: types[*ty].to_owned(),
                size,
                fields: out,
            });
        }
        Ok(Self { structs, by_name })
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    pub fn find(&self, name: &str) -> Option<&Struct> {
        self.index_of(name).map(|i| &self.structs[i])
    }
}

impl Struct {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}
