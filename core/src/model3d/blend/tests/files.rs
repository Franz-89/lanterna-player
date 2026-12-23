//! The test files: a quad and a triangle in the mesh layouts of Blender 2.7x, 2.8x to 3.5, 3.6
//! to 4.x and 5.x, in the matching containers.

use super::builder::{Blend, Dna, Head, V};

/// How the mesh data is stored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// Pointers of the mesh itself, scene with a list of bases (before 2.8).
    Pointers,
    /// `MVert`, `MLoop` and `MPoly` in custom data layers (2.8 to 3.5).
    Layers,
    /// `position`, `.corner_vert` and a face offset array (3.6 to 4.x).
    Attributes,
    /// The attribute storage (5.x).
    Storage,
}

impl Layout {
    pub fn head(self, wide: bool) -> Head {
        match (self, wide) {
            (Layout::Storage, _) => Head::New5,
            (Layout::Pointers, false) => Head::Old32Big,
            _ => Head::Old64,
        }
    }

    pub fn version(self) -> &'static str {
        match self {
            Layout::Pointers => "279",
            Layout::Layers => "280",
            Layout::Attributes => "402",
            Layout::Storage => "0500",
        }
    }
}

/// The structures the reader looks at.
pub fn dna(le: bool, ptr: usize) -> Dna {
    Dna::new(
        le,
        ptr,
        &[
            ("ListBase", &["void *first", "void *last"]),
            (
                "ID",
                &[
                    "void *next",
                    "void *prev",
                    "ID *newid",
                    "void *lib",
                    "char name[66]",
                    "short flag",
                ],
            ),
            (
                "FileGlobal",
                &[
                    "char subvstr[4]",
                    "Scene *curscene",
                    "ViewLayer *cur_view_layer",
                ],
            ),
            (
                "Scene",
                &[
                    "ID id",
                    "ListBase base",
                    "int lay",
                    "Collection *master_collection",
                    "ListBase view_layers",
                ],
            ),
            (
                "Collection",
                &[
                    "ID id",
                    "ListBase gobject",
                    "ListBase children",
                    "float dupli_ofs[3]",
                    "short flag",
                ],
            ),
            (
                "CollectionObject",
                &[
                    "CollectionObject *next",
                    "CollectionObject *prev",
                    "Object *ob",
                ],
            ),
            (
                "CollectionChild",
                &[
                    "CollectionChild *next",
                    "CollectionChild *prev",
                    "Collection *collection",
                ],
            ),
            (
                "ViewLayer",
                &[
                    "ViewLayer *next",
                    "ViewLayer *prev",
                    "ListBase object_bases",
                    "ListBase layer_collections",
                ],
            ),
            (
                "LayerCollection",
                &[
                    "LayerCollection *next",
                    "LayerCollection *prev",
                    "Collection *collection",
                    "short flag",
                    "ListBase layer_collections",
                ],
            ),
            (
                "Base",
                &[
                    "Base *next",
                    "Base *prev",
                    "Object *object",
                    "short flag",
                    "int lay",
                ],
            ),
            (
                "Object",
                &[
                    "ID id",
                    "short type",
                    "short partype",
                    "Object *parent",
                    "void *data",
                    "ListBase modifiers",
                    "Material **mat",
                    "char *matbits",
                    "int totcol",
                    "float loc[3]",
                    "float dloc[3]",
                    "float size[3]",
                    "float dscale[3]",
                    "float rot[3]",
                    "float drot[3]",
                    "float quat[4]",
                    "float dquat[4]",
                    "float rotAxis[3]",
                    "float drotAxis[3]",
                    "float rotAngle",
                    "float drotAngle",
                    "float parentinv[4][4]",
                    "char restrictflag",
                    "short rotmode",
                    "short transflag",
                    "Collection *dup_group",
                    "int lay",
                ],
            ),
            (
                "ModifierData",
                &[
                    "ModifierData *next",
                    "ModifierData *prev",
                    "int type",
                    "int mode",
                ],
            ),
            (
                "SubsurfModifierData",
                &["ModifierData modifier", "short levels"],
            ),
            (
                "TriangulateModifierData",
                &["ModifierData modifier", "int flag"],
            ),
            (
                "CustomDataLayer",
                &[
                    "int type",
                    "int offset",
                    "int flag",
                    "int active",
                    "int active_rnd",
                    "int uid",
                    "char name[64]",
                    "void *data",
                ],
            ),
            ("CustomData", &["CustomDataLayer *layers", "int totlayer"]),
            (
                "MVert",
                &["float co[3]", "char flag", "char bweight", "short pad"],
            ),
            ("MLoop", &["int v", "int e"]),
            (
                "MPoly",
                &[
                    "int loopstart",
                    "int totloop",
                    "short mat_nr",
                    "char flag",
                    "char pad",
                ],
            ),
            (
                "AttributeArray",
                &[
                    "void *data",
                    "void *sharing_info",
                    "int64_t size",
                    "int8_t is_single",
                ],
            ),
            ("AttributeSingle", &["void *data", "void *sharing_info"]),
            (
                "Attribute",
                &[
                    "char *name",
                    "short data_type",
                    "int8_t domain",
                    "int8_t storage_type",
                    "void *data",
                ],
            ),
            (
                "AttributeStorage",
                &["Attribute *dna_attributes", "int dna_attributes_num"],
            ),
            (
                "Mesh",
                &[
                    "ID id",
                    "Material **mat",
                    "int totvert",
                    "int totedge",
                    "int totpoly",
                    "int totloop",
                    "int *poly_offset_indices",
                    "AttributeStorage attribute_storage",
                    "CustomData vdata",
                    "CustomData edata",
                    "CustomData pdata",
                    "CustomData ldata",
                    "short totcol",
                    "ushort flag",
                    "float smoothresh",
                    "MPoly *mpoly",
                    "MLoop *mloop",
                    "MVert *mvert",
                ],
            ),
            (
                "Material",
                &[
                    "ID id",
                    "float r",
                    "float g",
                    "float b",
                    "float a",
                    "float roughness",
                    "float metallic",
                    "char use_nodes",
                    "char blend_flag",
                    "bNodeTree *nodetree",
                ],
            ),
            ("bNodeTree", &["ListBase nodes", "ListBase links"]),
            (
                "bNode",
                &[
                    "bNode *next",
                    "bNode *prev",
                    "ListBase inputs",
                    "ListBase outputs",
                    "char idname[64]",
                    "ID *id",
                    "void *storage",
                ],
            ),
            (
                "bNodeSocket",
                &[
                    "bNodeSocket *next",
                    "bNodeSocket *prev",
                    "char name[64]",
                    "short type",
                    "void *default_value",
                ],
            ),
            (
                "bNodeLink",
                &[
                    "bNodeLink *next",
                    "bNodeLink *prev",
                    "bNode *fromnode",
                    "bNode *tonode",
                    "bNodeSocket *fromsock",
                    "bNodeSocket *tosock",
                ],
            ),
            ("bNodeSocketValueRGBA", &["float value[4]"]),
            (
                "bNodeSocketValueFloat",
                &["int subtype", "float value", "float min", "float max"],
            ),
            ("PackedFile", &["int size", "int seek", "void *data"]),
            (
                "Image",
                &[
                    "ID id",
                    "char name[1024]",
                    "short source",
                    "PackedFile *packedfile",
                    "ListBase packedfiles",
                ],
            ),
        ],
    )
}

/// A mesh to write: points, and faces as lists of point indices.
pub struct Geometry<'a> {
    pub points: &'a [[f32; 3]],
    pub faces: &'a [&'a [i32]],
}

pub const QUAD: Geometry = Geometry {
    points: &[
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ],
    faces: &[&[0, 1, 2, 3]],
};

pub const TRIANGLE: Geometry = Geometry {
    points: &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    faces: &[&[0, 1, 2]],
};

/// The mesh block and its data at address `at` (data takes the addresses after it).
/// The mesh block is at `id_at` and its data from `at` on (two meshes may use the same `at`: the
/// memory Blender wrote them from is reused).
pub fn add_mesh(b: &mut Blend, layout: Layout, name: &str, id_at: u64, at: u64, g: &Geometry) {
    let dna = b.dna;
    let corners: Vec<i32> = g.faces.iter().flat_map(|f| f.iter().copied()).collect();
    let mut offsets = vec![0];
    for f in g.faces {
        offsets.push(offsets.last().unwrap() + f.len() as i32);
    }
    let (nv, np, nl) = (g.points.len(), g.faces.len(), corners.len());
    let id = format!("ME{name}");
    let counts = [
        ("totvert", V::I(nv as i64)),
        ("totpoly", V::I(np as i64)),
        ("totloop", V::I(nl as i64)),
    ];
    let points_flat: Vec<f32> = g.points.iter().flatten().copied().collect();
    let layer = |ty: i64, name: &str, data: u64| -> Vec<u8> {
        dna.emit(
            "CustomDataLayer",
            &[
                ("type", V::I(ty)),
                ("name", V::S(name)),
                ("data", V::P(data)),
            ],
        )
    };
    let mvert: Vec<Vec<u8>> = g
        .points
        .iter()
        .map(|p| dna.emit("MVert", &[("co", V::Fs(p))]))
        .collect();
    let mloop: Vec<Vec<u8>> = corners
        .iter()
        .map(|&v| dna.emit("MLoop", &[("v", V::I(i64::from(v)))]))
        .collect();
    let mpoly: Vec<Vec<u8>> = g
        .faces
        .iter()
        .enumerate()
        .map(|(i, f)| {
            dna.emit(
                "MPoly",
                &[
                    ("loopstart", V::I(offsets[i] as i64)),
                    ("totloop", V::I(f.len() as i64)),
                    ("flag", V::I(1)),
                ],
            )
        })
        .collect();
    match layout {
        Layout::Pointers => {
            let mut v: Vec<(&str, V)> = counts.to_vec();
            v.extend([
                ("mvert", V::P(at + 1)),
                ("mloop", V::P(at + 2)),
                ("mpoly", V::P(at + 3)),
            ]);
            add_with_name(b, &id, id_at, &v);
            b.array("DATA", "MVert", at + 1, mvert);
            b.array("DATA", "MLoop", at + 2, mloop);
            b.array("DATA", "MPoly", at + 3, mpoly);
        }
        Layout::Layers => {
            // The custom data of each domain: a layer array pointer and a count.
            let cd = |layers: u64| {
                dna.emit(
                    "CustomData",
                    &[("layers", V::P(layers)), ("totlayer", V::I(1))],
                )
            };
            let (vd, ld, pd) = (cd(at + 4), cd(at + 5), cd(at + 6));
            let mut v = counts.to_vec();
            v.extend([
                ("vdata", V::B(&vd)),
                ("ldata", V::B(&ld)),
                ("pdata", V::B(&pd)),
            ]);
            add_with_name(b, &id, id_at, &v);
            b.array("DATA", "MVert", at + 1, mvert);
            b.array("DATA", "MLoop", at + 2, mloop);
            b.array("DATA", "MPoly", at + 3, mpoly);
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 4,
                vec![layer(0, "", at + 1)],
            );
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 5,
                vec![layer(26, "", at + 2)],
            );
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 6,
                vec![layer(25, "", at + 3)],
            );
        }
        Layout::Attributes => {
            let cd = |layers: u64| {
                dna.emit(
                    "CustomData",
                    &[("layers", V::P(layers)), ("totlayer", V::I(1))],
                )
            };
            let (vd, ld) = (cd(at + 4), cd(at + 5));
            let mut v: Vec<(&str, V)> = counts.to_vec();
            v.extend([
                ("vdata", V::B(&vd)),
                ("ldata", V::B(&ld)),
                ("poly_offset_indices", V::P(at + 3)),
            ]);
            add_with_name(b, &id, id_at, &v);
            let pts = b.floats(&points_flat);
            b.bytes(at + 1, pts);
            let cv = b.ints(&corners);
            b.bytes(at + 2, cv);
            let off = b.ints(&offsets);
            b.bytes(at + 3, off);
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 4,
                vec![layer(48, "position", at + 1)],
            );
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 5,
                vec![layer(11, ".corner_vert", at + 2)],
            );
        }
        Layout::Storage => {
            let storage = dna.emit(
                "AttributeStorage",
                &[
                    ("dna_attributes", V::P(at + 1)),
                    ("dna_attributes_num", V::I(2)),
                ],
            );
            let mut v: Vec<(&str, V)> = counts.to_vec();
            v.extend([
                ("attribute_storage", V::B(&storage)),
                ("poly_offset_indices", V::P(at + 3)),
            ]);
            add_with_name(b, &id, id_at, &v);
            let attr = |name: u64, ty: i64, domain: i64, holder: u64| {
                dna.emit(
                    "Attribute",
                    &[
                        ("name", V::P(name)),
                        ("data_type", V::I(ty)),
                        ("domain", V::I(domain)),
                        ("storage_type", V::I(0)),
                        ("data", V::P(holder)),
                    ],
                )
            };
            b.array(
                "DATA",
                "Attribute",
                at + 1,
                vec![attr(at + 10, 7, 0, at + 12), attr(at + 11, 3, 3, at + 13)],
            );
            b.bytes(at + 10, b"position\0".to_vec());
            b.bytes(at + 11, b".corner_vert\0".to_vec());
            let holder = |data: u64, n: i64| {
                dna.emit("AttributeArray", &[("data", V::P(data)), ("size", V::I(n))])
            };
            let (h1, h2) = (holder(at + 14, nv as i64), holder(at + 15, nl as i64));
            let ix = dna.index("AttributeArray");
            b.raw("DATA", ix, at + 12, 1, h1);
            b.raw("DATA", ix, at + 13, 1, h2);
            let pts = b.floats(&points_flat);
            b.bytes(at + 14, pts);
            let cv = b.ints(&corners);
            b.bytes(at + 15, cv);
            let off = b.ints(&offsets);
            b.bytes(at + 3, off);
        }
    }
}

/// An ID block named `name` (the first two letters are its code) with the given members.
fn add_with_name(b: &mut Blend, name: &str, at: u64, values: &[(&str, V)]) {
    let dna = b.dna;
    let id = dna.emit("ID", &[("name", V::S(name))]);
    let mut v: Vec<(&str, V)> = values.to_vec();
    v.insert(0, ("id", V::B(&id)));
    let st = match &name[..2] {
        "ME" => "Mesh",
        "OB" => "Object",
        "SC" => "Scene",
        "GR" => "Collection",
        "MA" => "Material",
        _ => panic!("unknown ID code"),
    };
    b.add(&name[..2], st, at, &v);
}

/// What a test file has beyond the quad object and its triangle child.
#[derive(Default, Clone)]
pub struct Extras {
    /// Modifiers of the quad object: struct name and `mode`.
    pub modifiers: Vec<(&'static str, i64)>,
    /// The triangle is hidden in the viewport.
    pub hide_triangle: bool,
    /// Each object is the parent of the other, and the list of bases loops.
    pub cycles: bool,
    /// Both meshes keep their data at the same addresses.
    pub shared_addresses: bool,
    /// A material on the quad: a Principled node with a packed image.
    pub material: bool,
    /// The preview block of the file (width, height, pixels from the bottom row).
    pub preview: Option<(i32, i32, Vec<u8>)>,
}

/// A 1 x 1 PNG.
pub const PNG: [u8; 67] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae,
];

/// The scene: one quad object with a triangle child, in the container of `layout`. `wide` picks
/// 64-bit little endian for the layouts that have a choice.
pub fn scene(layout: Layout, wide: bool, extras: &Extras) -> Vec<u8> {
    let (le, ptr) = match layout.head(wide) {
        Head::Old32Big => (false, 4),
        _ => (true, 8),
    };
    let dna = dna(le, ptr);
    let mut b = Blend::new(&dna, layout.head(wide), layout.version());
    let (scene, master, ob1, ob2, me1, me2) = (0x1000u64, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000);
    let (vl, lc, base1, base2, co1, co2) = (0x1100u64, 0x1200, 0x1300, 0x1400, 0x2100, 0x2200);
    let list = |a: u64, z: u64| dna.emit("ListBase", &[("first", V::P(a)), ("last", V::P(z))]);
    if let Some((w, h, pixels)) = &extras.preview {
        let mut data = b.ints(&[*w, *h]);
        data.extend(pixels);
        b.raw("TEST", 0, 0, 1, data);
    }
    b.add(
        "GLOB",
        "FileGlobal",
        0x900,
        &[("curscene", V::P(scene)), ("cur_view_layer", V::P(vl))],
    );
    // The second base points back at the first when the lists loop.
    let loop_to = if extras.cycles { base1 } else { 0 };
    let sc = dna.emit("ID", &[("name", V::S("SCScene"))]);
    if layout == Layout::Pointers {
        b.add(
            "SC",
            "Scene",
            scene,
            &[
                ("id", V::B(&sc)),
                ("lay", V::I(1)),
                ("base", V::B(&list(base1, base2))),
            ],
        );
        b.add(
            "DATA",
            "Base",
            base1,
            &[
                ("next", V::P(base2)),
                ("object", V::P(ob1)),
                ("lay", V::I(1)),
            ],
        );
        b.add(
            "DATA",
            "Base",
            base2,
            &[
                ("next", V::P(loop_to)),
                ("object", V::P(ob2)),
                ("lay", V::I(1)),
            ],
        );
    } else {
        b.add(
            "SC",
            "Scene",
            scene,
            &[
                ("id", V::B(&sc)),
                ("master_collection", V::P(master)),
                ("view_layers", V::B(&list(vl, vl))),
            ],
        );
        b.add(
            "DATA",
            "ViewLayer",
            vl,
            &[
                ("object_bases", V::B(&list(base1, base2))),
                ("layer_collections", V::B(&list(lc, lc))),
            ],
        );
        b.add(
            "DATA",
            "LayerCollection",
            lc,
            &[("collection", V::P(master))],
        );
        b.add(
            "DATA",
            "Base",
            base1,
            &[("next", V::P(base2)), ("object", V::P(ob1))],
        );
        b.add(
            "DATA",
            "Base",
            base2,
            &[("next", V::P(loop_to)), ("object", V::P(ob2))],
        );
        let gr = dna.emit("ID", &[("name", V::S("GRScene Collection"))]);
        b.add(
            "GR",
            "Collection",
            master,
            &[("id", V::B(&gr)), ("gobject", V::B(&list(co1, co2)))],
        );
        b.add(
            "DATA",
            "CollectionObject",
            co1,
            &[("next", V::P(co2)), ("ob", V::P(ob1))],
        );
        b.add(
            "DATA",
            "CollectionObject",
            co2,
            &[("next", V::P(loop_to.min(co1))), ("ob", V::P(ob2))],
        );
    }
    let unit = [
        1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    let (mat_ptr, modifier_first) = (0x8000u64, 0x9000u64);
    let modifiers = &extras.modifiers;
    let object = |b: &mut Blend,
                  name: &str,
                  at: u64,
                  data: u64,
                  parent: u64,
                  loc: [f32; 3],
                  size: [f32; 3]| {
        let id = dna.emit("ID", &[("name", V::S(name))]);
        let first = if at == ob1 && !modifiers.is_empty() {
            modifier_first
        } else {
            0
        };
        let mut v = vec![
            ("id", V::B(&id)),
            ("type", V::I(1)),
            ("data", V::P(data)),
            ("parent", V::P(parent)),
            ("loc", V::Fs(&loc)),
            ("size", V::Fs(&size)),
            ("dscale", V::Fs(&[1.0, 1.0, 1.0])),
            ("parentinv", V::Fs(&unit)),
            ("quat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
            ("dquat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
            ("rotmode", V::I(1)),
            ("lay", V::I(1)),
        ];
        let own_modifiers = dna.emit("ListBase", &[("first", V::P(first)), ("last", V::P(first))]);
        v.push(("modifiers", V::B(&own_modifiers)));
        if extras.material && at == ob1 {
            v.extend([
                ("mat", V::P(mat_ptr)),
                ("matbits", V::P(mat_ptr + 3)),
                ("totcol", V::I(1)),
            ]);
        }
        if extras.hide_triangle && at == ob2 {
            v.push(("restrictflag", V::I(1)));
        }
        b.add("OB", "Object", at, &v);
    };
    object(
        &mut b,
        "OBQuad",
        ob1,
        me1,
        if extras.cycles { ob2 } else { 0 },
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 2.0],
    );
    if extras.material {
        // The object's array of material pointers follows the object.
        let array = b.pointers(&[mat_ptr + 1]);
        b.bytes(mat_ptr, array);
        b.bytes(mat_ptr + 3, vec![1]);
    }
    for (i, (name, mode)) in modifiers.iter().enumerate() {
        let at = modifier_first + 0x10 * i as u64;
        let next = if i + 1 < modifiers.len() {
            at + 0x10
        } else {
            0
        };
        let base = dna.emit(
            "ModifierData",
            &[("next", V::P(next)), ("mode", V::I(*mode))],
        );
        b.add("DATA", name, at, &[("modifier", V::B(&base))]);
    }
    object(
        &mut b,
        "OBTriangle",
        ob2,
        me2,
        ob1,
        [0.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
    );
    let data_at = |me: u64| if extras.shared_addresses { 0x7000 } else { me };
    add_mesh(&mut b, layout, "Quad", me1, data_at(me1), &QUAD);
    add_mesh(&mut b, layout, "Triangle", me2, data_at(me2), &TRIANGLE);
    if extras.material {
        add_material(&mut b, mat_ptr);
    }
    b.finish()
}

/// A material with a Principled node: base colour from a packed image, metallic 0.5, roughness
/// 0.25, an emission colour with a strength.
fn add_material(b: &mut Blend, at: u64) {
    let dna = b.dna;
    let list = |a: u64, z: u64| dna.emit("ListBase", &[("first", V::P(a)), ("last", V::P(z))]);
    let id = dna.emit("ID", &[("name", V::S("MAShiny"))]);
    let tree = at + 2;
    b.add(
        "MA",
        "Material",
        at + 1,
        &[
            ("id", V::B(&id)),
            ("use_nodes", V::I(1)),
            ("nodetree", V::P(tree)),
        ],
    );
    let (principled, image_node, image) = (at + 0x10, at + 0x20, at + 0x1000);
    b.add(
        "DATA",
        "bNodeTree",
        tree,
        &[
            ("nodes", V::B(&list(principled, image_node))),
            ("links", V::B(&list(at + 0x40, at + 0x40))),
        ],
    );
    // Sockets: Base Color, Metallic, Roughness, Emission Color, Emission Strength.
    let names = [
        "Base Color",
        "Metallic",
        "Roughness",
        "Emission Color",
        "Emission Strength",
    ];
    let socket = |i: usize| at + 0x100 + 0x10 * i as u64;
    let value = |i: usize| at + 0x200 + 0x10 * i as u64;
    b.add(
        "DATA",
        "bNode",
        principled,
        &[
            ("next", V::P(image_node)),
            ("idname", V::S("ShaderNodeBsdfPrincipled")),
            ("inputs", V::B(&list(socket(0), socket(4)))),
        ],
    );
    b.add(
        "DATA",
        "bNode",
        image_node,
        &[("idname", V::S("ShaderNodeTexImage")), ("id", V::P(image))],
    );
    for (i, name) in names.iter().enumerate() {
        let next = if i + 1 < names.len() {
            socket(i + 1)
        } else {
            0
        };
        b.add(
            "DATA",
            "bNodeSocket",
            socket(i),
            &[
                ("next", V::P(next)),
                ("name", V::S(name)),
                ("default_value", V::P(value(i))),
            ],
        );
    }
    b.add(
        "DATA",
        "bNodeSocketValueRGBA",
        value(0),
        &[("value", V::Fs(&[0.2, 0.4, 0.6, 1.0]))],
    );
    b.add(
        "DATA",
        "bNodeSocketValueFloat",
        value(1),
        &[("value", V::F(0.5))],
    );
    b.add(
        "DATA",
        "bNodeSocketValueFloat",
        value(2),
        &[("value", V::F(0.25))],
    );
    b.add(
        "DATA",
        "bNodeSocketValueRGBA",
        value(3),
        &[("value", V::Fs(&[1.0, 0.0, 0.0, 1.0]))],
    );
    b.add(
        "DATA",
        "bNodeSocketValueFloat",
        value(4),
        &[("value", V::F(2.0))],
    );
    b.add(
        "DATA",
        "bNodeLink",
        at + 0x40,
        &[
            ("fromnode", V::P(image_node)),
            ("tonode", V::P(principled)),
            ("tosock", V::P(socket(0))),
        ],
    );
    let image_id = dna.emit("ID", &[("name", V::S("IMtexture"))]);
    b.add(
        "IM",
        "Image",
        image,
        &[
            ("id", V::B(&image_id)),
            ("source", V::I(1)),
            ("packedfile", V::P(at + 0x50)),
        ],
    );
    b.add(
        "DATA",
        "PackedFile",
        at + 0x50,
        &[("size", V::I(PNG.len() as i64)), ("data", V::P(at + 0x60))],
    );
    b.bytes(at + 0x60, PNG.to_vec());
}
