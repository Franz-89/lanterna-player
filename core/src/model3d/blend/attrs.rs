//! The data layers of a mesh, in the three ways Blender stored them: custom data layers (2.8 to
//! 4.x), plain named attributes in the same layers (3.x and 4.x) and the attribute storage of 5.x.
//! Every layer is reduced to a name, a domain, an element kind and its bytes.

use super::file::{File, Rec};

/// Where an attribute has its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Domain {
    Point,
    Edge,
    Face,
    Corner,
}

/// What one element of an attribute is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Bool,
    Int8,
    Int32,
    Int32x2,
    Float,
    Float2,
    Float3,
    /// Four bytes, sRGB.
    ByteColor,
    /// Four floats, linear.
    FloatColor,
}

impl Kind {
    pub fn size(self) -> usize {
        match self {
            Kind::Bool | Kind::Int8 => 1,
            Kind::Int32 | Kind::Float | Kind::ByteColor => 4,
            Kind::Int32x2 | Kind::Float2 => 8,
            Kind::Float3 => 12,
            Kind::FloatColor => 16,
        }
    }

    /// The kind of a custom data layer type, when it is one of the generic attribute types.
    fn of_layer(ty: i32) -> Option<Self> {
        Some(match ty {
            10 => Kind::Float,
            11 => Kind::Int32,
            17 => Kind::ByteColor,
            45 => Kind::Int8,
            46 => Kind::Int32x2,
            47 => Kind::FloatColor,
            48 => Kind::Float3,
            49 => Kind::Float2,
            50 => Kind::Bool,
            _ => return None,
        })
    }

    /// The kind of an attribute of the 5.x storage.
    fn of_storage(ty: i16) -> Option<Self> {
        Some(match ty {
            0 => Kind::Bool,
            1 => Kind::Int8,
            3 => Kind::Int32,
            4 => Kind::Int32x2,
            5 => Kind::Float,
            6 => Kind::Float2,
            7 => Kind::Float3,
            9 => Kind::ByteColor,
            10 => Kind::FloatColor,
            _ => return None,
        })
    }
}

/// A named run of values.
#[derive(Clone)]
pub(crate) struct Attr<'a> {
    pub domain: Domain,
    pub name: String,
    pub kind: Kind,
    bytes: &'a [u8],
    /// One value stands for every element.
    single: bool,
    le: bool,
}

impl<'a> Attr<'a> {
    /// True when the attribute has a value for each of `count` elements.
    pub fn covers(&self, count: usize) -> bool {
        self.single && !self.bytes.is_empty() || self.bytes.len() / self.kind.size() >= count
    }

    fn at(&self, i: usize) -> &'a [u8] {
        let size = self.kind.size();
        let from = if self.single { 0 } else { i * size };
        self.bytes
            .get(from..from + size)
            .unwrap_or(&[0; 16][..size])
    }

    fn f32_at(&self, i: usize, k: usize) -> f32 {
        let b: [u8; 4] = self.at(i)[4 * k..4 * k + 4].try_into().unwrap_or_default();
        if self.le {
            f32::from_le_bytes(b)
        } else {
            f32::from_be_bytes(b)
        }
    }

    fn i32_at(&self, i: usize, k: usize) -> i32 {
        let b: [u8; 4] = self.at(i)[4 * k..4 * k + 4].try_into().unwrap_or_default();
        if self.le {
            i32::from_le_bytes(b)
        } else {
            i32::from_be_bytes(b)
        }
    }

    pub fn float3(&self, i: usize) -> [f32; 3] {
        [self.f32_at(i, 0), self.f32_at(i, 1), self.f32_at(i, 2)]
    }

    pub fn float2(&self, i: usize) -> [f32; 2] {
        [self.f32_at(i, 0), self.f32_at(i, 1)]
    }

    pub fn int(&self, i: usize) -> i32 {
        match self.kind {
            Kind::Bool | Kind::Int8 => i32::from(self.at(i)[0]),
            _ => self.i32_at(i, 0),
        }
    }

    pub fn int2(&self, i: usize) -> [i32; 2] {
        [self.i32_at(i, 0), self.i32_at(i, 1)]
    }

    pub fn flag(&self, i: usize) -> bool {
        self.at(i)[0] != 0
    }

    /// A colour as an sRGB byte colour with a linear alpha: byte colours as they are, float colours
    /// converted.
    pub fn color(&self, i: usize) -> [u8; 4] {
        match self.kind {
            Kind::ByteColor => {
                let b = self.at(i);
                [b[0], b[1], b[2], b[3]]
            }
            _ => {
                use super::super::color::{alpha_u8, linear_to_srgb_u8};
                [
                    linear_to_srgb_u8(self.f32_at(i, 0)),
                    linear_to_srgb_u8(self.f32_at(i, 1)),
                    linear_to_srgb_u8(self.f32_at(i, 2)),
                    alpha_u8(self.f32_at(i, 3)),
                ]
            }
        }
    }
}

/// A layer of the custom data of a mesh, whatever it holds.
pub(crate) struct Layer<'a> {
    pub ty: i32,
    pub name: String,
    pub active_render: i32,
    pub data: &'a [u8],
}

/// The layers of one `CustomData`, with each layer's bytes (empty when the pointer leads nowhere).
pub(crate) fn layers<'a>(file: &File<'a>, custom: Rec<'_, 'a>) -> Vec<Layer<'a>> {
    let Some(st) = file.dna.index_of("CustomDataLayer") else {
        return Vec::new();
    };
    let stride = file.dna.structs[st].size;
    let total = usize::try_from(custom.int("totlayer")).unwrap_or(0);
    let Some(bytes) = custom.bytes("layers") else {
        return Vec::new();
    };
    (0..total.min(bytes.len() / stride.max(1)))
        .map(|i| {
            let rec = Rec {
                file,
                data: &bytes[i * stride..],
                st,
                group: custom.group,
            };
            Layer {
                ty: rec.int("type") as i32,
                name: rec.string("name"),
                active_render: rec.int("active_rnd") as i32,
                data: rec.bytes("data").unwrap_or(&[]),
            }
        })
        .collect()
}

/// Every attribute of the mesh: the generic layers of the four custom data blocks and the
/// attribute storage.
pub(crate) fn attributes<'a>(file: &File<'a>, mesh: &Rec<'_, 'a>) -> Vec<Attr<'a>> {
    let mut out = Vec::new();
    for (name, domain) in [
        ("vdata", Domain::Point),
        ("edata", Domain::Edge),
        ("pdata", Domain::Face),
        ("ldata", Domain::Corner),
    ] {
        let Some(custom) = mesh.sub(name) else {
            continue;
        };
        for layer in layers(file, custom) {
            if let Some(kind) = Kind::of_layer(layer.ty) {
                out.push(Attr {
                    domain,
                    name: layer.name,
                    kind,
                    bytes: layer.data,
                    single: false,
                    le: file.le,
                });
            }
        }
    }
    let Some(storage) = mesh.sub("attribute_storage") else {
        return out;
    };
    let (Some(st), Some(bytes)) = (
        file.dna.index_of("Attribute"),
        storage.bytes("dna_attributes"),
    ) else {
        return out;
    };
    let stride = file.dna.structs[st].size;
    let total = usize::try_from(storage.int("dna_attributes_num")).unwrap_or(0);
    for i in 0..total.min(bytes.len() / stride.max(1)) {
        let rec = Rec {
            file,
            data: &bytes[i * stride..],
            st,
            group: storage.group,
        };
        let domain = match rec.int("domain") {
            0 => Domain::Point,
            1 => Domain::Edge,
            2 => Domain::Face,
            3 => Domain::Corner,
            _ => continue,
        };
        let (Some(name), Some(kind)) = (
            rec.pointed_string("name"),
            Kind::of_storage(rec.int("data_type") as i16),
        ) else {
            continue;
        };
        // The pointer leads to an array (storage type 0) or to a single value (1).
        let single = rec.int("storage_type") == 1;
        let bytes = rec.target("data").and_then(|h| match h.type_name() {
            "AttributeArray" | "AttributeSingle" => h.bytes("data"),
            _ => None,
        });
        if let Some(bytes) = bytes {
            out.push(Attr {
                domain,
                name,
                kind,
                bytes,
                single,
                le: file.le,
            });
        }
    }
    out
}

/// The attribute of this name in this domain.
pub(crate) fn find<'x, 'a>(
    attrs: &'x [Attr<'a>],
    domain: Domain,
    name: &str,
) -> Option<&'x Attr<'a>> {
    attrs.iter().find(|a| a.domain == domain && a.name == name)
}
