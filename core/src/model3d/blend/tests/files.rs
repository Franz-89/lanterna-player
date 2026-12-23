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
                "Library",
                &["ID id", "char filepath[1024]", "PackedFile *packedfile"],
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
    /// Faces are flat shaded (the 3.6 to 4.x layout only).
    pub flat: bool,
    /// A colour attribute of one value everywhere: on the corners (else the points), as bytes
    /// (else floats). The colour is [`COLOR`] in linear light.
    pub colors: Option<Colors>,
}

#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub corner: bool,
    pub byte: bool,
}

/// The colour the colour attributes hold, linear, and the bytes Blender stores for it (sRGB).
pub const COLOR: [f32; 4] = [0.2, 0.5, 0.8, 1.0];
pub const COLOR_BYTES: [u8; 4] = [124, 188, 231, 255];

pub const QUAD: Geometry = Geometry {
    points: &[
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ],
    faces: &[&[0, 1, 2, 3]],
    flat: false,
    colors: None,
};

pub const TRIANGLE: Geometry = Geometry {
    points: &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    faces: &[&[0, 1, 2]],
    flat: false,
    colors: None,
};

/// The mesh block and its data at address `at` (data takes the addresses after it).
/// The mesh block is at `id_at` and its data from `at` on (two meshes may use the same `at`: the
/// memory Blender wrote them from is reused).
pub fn add_mesh(
    b: &mut Blend,
    layout: Layout,
    name: &str,
    id_at: u64,
    at: u64,
    g: &Geometry,
    extra: &[(&str, V)],
) {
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
    let mvert = || -> Vec<Vec<u8>> {
        g.points
            .iter()
            .map(|p| dna.emit("MVert", &[("co", V::Fs(p))]))
            .collect()
    };
    let mloop = || -> Vec<Vec<u8>> {
        corners
            .iter()
            .map(|&v| dna.emit("MLoop", &[("v", V::I(i64::from(v)))]))
            .collect()
    };
    let mpoly = || -> Vec<Vec<u8>> {
        g.faces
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
            .collect()
    };
    // The colour attribute: its layer type for the legacy layouts, its bytes.
    let colour = g.colors.map(|c| {
        let n = if c.corner { nl } else { nv };
        let data: Vec<u8> = if c.byte {
            COLOR_BYTES.repeat(n)
        } else {
            b.floats(&COLOR).repeat(n)
        };
        (c, data)
    });
    let extra_v = usize::from(colour.as_ref().is_some_and(|c| !c.0.corner));
    let extra_l = usize::from(colour.as_ref().is_some_and(|c| c.0.corner));
    let layer_type = |c: Colors| if c.byte { 17 } else { 47 };
    match layout {
        Layout::Pointers => {
            let mut v: Vec<(&str, V)> = counts.to_vec();
            v.extend([
                ("mvert", V::P(at + 1)),
                ("mloop", V::P(at + 2)),
                ("mpoly", V::P(at + 3)),
            ]);
            v.extend(extra.iter().cloned());
            add_with_name(b, &id, id_at, &v);
            b.array("DATA", "MVert", at + 1, mvert());
            b.array("DATA", "MLoop", at + 2, mloop());
            b.array("DATA", "MPoly", at + 3, mpoly());
        }
        Layout::Layers => {
            // The custom data of each domain: a layer array pointer and a count.
            let cd = |layers: u64, count: usize| {
                dna.emit(
                    "CustomData",
                    &[("layers", V::P(layers)), ("totlayer", V::I(count as i64))],
                )
            };
            let (vd, ld, pd) = (
                cd(at + 4, 1 + extra_v),
                cd(at + 5, 1 + extra_l),
                cd(at + 6, 1),
            );
            let mut v = counts.to_vec();
            v.extend([
                ("vdata", V::B(&vd)),
                ("ldata", V::B(&ld)),
                ("pdata", V::B(&pd)),
            ]);
            v.extend(extra.iter().cloned());
            add_with_name(b, &id, id_at, &v);
            b.array("DATA", "MVert", at + 1, mvert());
            b.array("DATA", "MLoop", at + 2, mloop());
            b.array("DATA", "MPoly", at + 3, mpoly());
            let mut vl = vec![layer(0, "", at + 1)];
            let mut ll = vec![layer(26, "", at + 2)];
            if let Some((c, data)) = &colour {
                let target = if c.corner { &mut ll } else { &mut vl };
                target.push(layer(layer_type(*c), "Col", at + 7));
                b.bytes(at + 7, data.clone());
            }
            b.array("DATA", "CustomDataLayer", at + 4, vl);
            b.array("DATA", "CustomDataLayer", at + 5, ll);
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 6,
                vec![layer(25, "", at + 3)],
            );
        }
        Layout::Attributes => {
            let cd = |layers: u64, count: usize| {
                dna.emit(
                    "CustomData",
                    &[("layers", V::P(layers)), ("totlayer", V::I(count as i64))],
                )
            };
            let (vd, ld, pd) = (
                cd(at + 4, 1 + extra_v),
                cd(at + 5, 1 + extra_l),
                cd(at + 6, 1),
            );
            let mut v: Vec<(&str, V)> = counts.to_vec();
            v.extend([
                ("vdata", V::B(&vd)),
                ("ldata", V::B(&ld)),
                ("poly_offset_indices", V::P(at + 3)),
            ]);
            if g.flat {
                v.push(("pdata", V::B(&pd)));
            }
            v.extend(extra.iter().cloned());
            add_with_name(b, &id, id_at, &v);
            let pts = b.floats(&points_flat);
            b.bytes(at + 1, pts);
            let cv = b.ints(&corners);
            b.bytes(at + 2, cv);
            let off = b.ints(&offsets);
            b.bytes(at + 3, off);
            let mut vl = vec![layer(48, "position", at + 1)];
            let mut ll = vec![layer(11, ".corner_vert", at + 2)];
            if let Some((c, data)) = &colour {
                let target = if c.corner { &mut ll } else { &mut vl };
                target.push(layer(layer_type(*c), "Col", at + 7));
                b.bytes(at + 7, data.clone());
            }
            b.array("DATA", "CustomDataLayer", at + 4, vl);
            b.array("DATA", "CustomDataLayer", at + 5, ll);
            b.array(
                "DATA",
                "CustomDataLayer",
                at + 6,
                vec![layer(50, "sharp_face", at + 8)],
            );
            b.bytes(at + 8, vec![1; np]);
        }
        Layout::Storage => {
            let count = 2 + usize::from(colour.is_some());
            let storage = dna.emit(
                "AttributeStorage",
                &[
                    ("dna_attributes", V::P(at + 1)),
                    ("dna_attributes_num", V::I(count as i64)),
                ],
            );
            let mut v: Vec<(&str, V)> = counts.to_vec();
            v.extend([
                ("attribute_storage", V::B(&storage)),
                ("poly_offset_indices", V::P(at + 3)),
            ]);
            v.extend(extra.iter().cloned());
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
            let mut attributes = vec![attr(at + 10, 7, 0, at + 12), attr(at + 11, 3, 3, at + 13)];
            if let Some((c, _)) = &colour {
                // Colour attributes: float colour is type 10, byte colour 9; points are domain 0,
                // corners 3.
                attributes.push(attr(
                    at + 16,
                    if c.byte { 9 } else { 10 },
                    if c.corner { 3 } else { 0 },
                    at + 17,
                ));
            }
            b.array("DATA", "Attribute", at + 1, attributes);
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
            if let Some((c, data)) = &colour {
                b.bytes(at + 16, b"Col\0".to_vec());
                let n = if c.corner { nl } else { nv };
                b.raw("DATA", ix, at + 17, 1, holder(at + 18, n as i64));
                b.bytes(at + 18, data.clone());
            }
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
    /// A colour attribute on the quad; its material reads it when `material` is set.
    pub colors: Option<Colors>,
    /// The material takes its colour from the vertex colour node instead of the image.
    pub vertex_color_material: bool,
    /// Levels of collections in a fan-out DAG below the scene collection, each level holding the
    /// next one twice (2^levels paths), in the collection tree and in the layer collection tree.
    pub dag: usize,
    /// No view layer is named: the collection tree is walked as it is.
    pub without_layer: bool,
    /// Faces of the quad object's mesh, replaced by this many star shaped polygons of 200 corners.
    pub stars: Option<usize>,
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
    let dag_first = |at: u64| {
        if extras.dag > 0 {
            list(at, at + 0x200)
        } else {
            list(0, 0)
        }
    };
    let layer = if extras.without_layer { 0 } else { vl };
    b.add(
        "GLOB",
        "FileGlobal",
        0x900,
        &[("curscene", V::P(scene)), ("cur_view_layer", V::P(layer))],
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
                ("view_layers", V::B(&list(layer, layer))),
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
            &[
                ("collection", V::P(master)),
                ("layer_collections", V::B(&dag_first(DAG_LAYER))),
            ],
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
            &[
                ("id", V::B(&gr)),
                ("gobject", V::B(&list(co1, co2))),
                ("children", V::B(&dag_first(DAG_CHILD))),
            ],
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
        add_dag(&mut b, extras.dag);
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
            v.extend([("mat", V::P(mat_ptr)), ("totcol", V::I(1))]);
            if !extras.vertex_color_material {
                v.push(("matbits", V::P(mat_ptr + 3)));
            }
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
    if extras.material && !extras.vertex_color_material {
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
    let star: Vec<[f32; 3]> = (0..200)
        .map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 200.0).sin_cos();
            let r = if i % 2 == 0 { 1.0 } else { 0.4 };
            [r * c, r * s, 0.0]
        })
        .collect();
    let ring: Vec<i32> = (0..200).collect();
    let rings: Vec<&[i32]> = vec![&ring[..]; extras.stars.unwrap_or(0)];
    let quad = match extras.stars {
        Some(_) => Geometry {
            points: &star,
            faces: &rings,
            flat: true,
            colors: None,
        },
        None => Geometry {
            colors: extras.colors,
            ..QUAD
        },
    };
    // The vertex colour material is the mesh's own; the other one is linked to the object.
    let mesh_material: Vec<(&str, V)> = if extras.vertex_color_material {
        vec![("mat", V::P(mat_ptr)), ("totcol", V::I(1))]
    } else {
        Vec::new()
    };
    add_mesh(
        &mut b,
        layout,
        "Quad",
        me1,
        data_at(me1),
        &quad,
        &mesh_material,
    );
    if extras.vertex_color_material {
        // The mesh's array of material pointers follows the mesh.
        let array = b.pointers(&[mat_ptr + 1]);
        b.bytes(mat_ptr, array);
    }
    add_mesh(
        &mut b,
        layout,
        "Triangle",
        me2,
        data_at(me2),
        &TRIANGLE,
        &[],
    );
    if extras.material {
        add_material(&mut b, mat_ptr, extras.vertex_color_material);
    }
    b.finish()
}

/// A material with a Principled node: base colour from a packed image, metallic 0.5, roughness
/// 0.25, an emission colour with a strength.
fn add_material(b: &mut Blend, at: u64, vertex: bool) {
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
        &[
            (
                "idname",
                V::S(if vertex {
                    "ShaderNodeVertexColor"
                } else {
                    "ShaderNodeTexImage"
                }),
            ),
            ("id", V::P(image)),
        ],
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

/// Where the first collection of the fan-out DAG is.
const DAG_CHILD: u64 = 0x10_0000;
const DAG_COLLECTION: u64 = 0x20_0000;
const DAG_LAYER: u64 = 0x30_0000;
const DAG_STEP: u64 = 0x400;

/// `levels` collections in a row, each held twice by the one before it, as children of the scene
/// collection and as layer collections: the paths through them double at every level.
fn add_dag(b: &mut Blend, levels: usize) {
    let dna = b.dna;
    let list = |a: u64, z: u64| dna.emit("ListBase", &[("first", V::P(a)), ("last", V::P(z))]);
    for k in 0..levels as u64 {
        let (child, layer, coll) = (
            DAG_CHILD + k * DAG_STEP,
            DAG_LAYER + k * DAG_STEP,
            DAG_COLLECTION + k * DAG_STEP,
        );
        let last_level = k + 1 == levels as u64;
        let (next_child, next_layer) = (child + DAG_STEP, layer + DAG_STEP);
        let id = dna.emit("ID", &[("name", V::S("GRLevel"))]);
        let (children, layers) = if last_level {
            (list(0, 0), list(0, 0))
        } else {
            (
                list(next_child, next_child + 0x200),
                list(next_layer, next_layer + 0x200),
            )
        };
        // Two entries of each level, both holding the same lists.
        for half in [0u64, 0x200] {
            let next_of = |at: u64| if half == 0 { at + 0x200 } else { 0 };
            b.add(
                "DATA",
                "CollectionChild",
                child + half,
                &[("next", V::P(next_of(child))), ("collection", V::P(coll))],
            );
            b.add(
                "DATA",
                "LayerCollection",
                layer + half,
                &[
                    ("next", V::P(next_of(layer))),
                    ("collection", V::P(coll)),
                    ("layer_collections", V::B(&layers)),
                ],
            );
        }
        b.add(
            "GR",
            "Collection",
            coll,
            &[("id", V::B(&id)), ("children", V::B(&children))],
        );
    }
}

/// A scene whose only object is an empty showing a collection that holds `k` empties, each showing
/// the same collection: no mesh anywhere, and `k` to the power of the depth limit of instances.
pub fn instancing(k: usize) -> Vec<u8> {
    let dna = dna(true, 8);
    let mut b = Blend::new(&dna, Head::Old64, "402");
    let (scene, master, vl, lc, base, co, coll) = (
        0x1000u64, 0x2000u64, 0x1100u64, 0x1200u64, 0x1300u64, 0x2100u64, 0x3000u64,
    );
    let empty = |i: usize| 0x20000 + 0x400 * i as u64;
    let list = |a: u64, z: u64| dna.emit("ListBase", &[("first", V::P(a)), ("last", V::P(z))]);
    b.add(
        "GLOB",
        "FileGlobal",
        0x900,
        &[("curscene", V::P(scene)), ("cur_view_layer", V::P(vl))],
    );
    let sc = dna.emit("ID", &[("name", V::S("SCScene"))]);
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
            ("object_bases", V::B(&list(base, base))),
            ("layer_collections", V::B(&list(lc, lc))),
        ],
    );
    b.add(
        "DATA",
        "LayerCollection",
        lc,
        &[("collection", V::P(master))],
    );
    b.add("DATA", "Base", base, &[("object", V::P(empty(0)))]);
    let gr = dna.emit("ID", &[("name", V::S("GRScene Collection"))]);
    b.add(
        "GR",
        "Collection",
        master,
        &[("id", V::B(&gr)), ("gobject", V::B(&list(co, co)))],
    );
    b.add("DATA", "CollectionObject", co, &[("ob", V::P(empty(0)))]);
    let gr = dna.emit("ID", &[("name", V::S("GRInstanced"))]);
    let entry = |i: usize| 0x4000 + 0x100 * i as u64;
    b.add(
        "GR",
        "Collection",
        coll,
        &[
            ("id", V::B(&gr)),
            ("gobject", V::B(&list(entry(0), entry(k - 1)))),
        ],
    );
    for i in 0..k {
        let next = if i + 1 < k { entry(i + 1) } else { 0 };
        b.add(
            "DATA",
            "CollectionObject",
            entry(i),
            &[("next", V::P(next)), ("ob", V::P(empty(i)))],
        );
    }
    for i in 0..k {
        let id = dna.emit("ID", &[("name", V::S("OBEmpty"))]);
        b.add(
            "OB",
            "Object",
            empty(i),
            &[
                ("id", V::B(&id)),
                ("type", V::I(0)),
                ("transflag", V::I(1 << 8)),
                ("dup_group", V::P(coll)),
                ("size", V::Fs(&[1.0, 1.0, 1.0])),
                ("dscale", V::Fs(&[1.0, 1.0, 1.0])),
                ("quat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
                ("dquat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
                ("rotmode", V::I(1)),
            ],
        );
    }
    b.finish()
}

/// A scene shaped like a forest: `n` empties, each showing the same collection, which holds one
/// triangle object. With `shared` set the collection is instead one of `n` (at most a thousand
/// are kept apart) that each hold the same child, and that child lists `shared` entries.
pub fn forest(n: usize, shared: Option<usize>) -> Vec<u8> {
    let dna = dna(true, 8);
    let mut b = Blend::new(&dna, Head::Old64, "402");
    let (scene, master, vl, lc) = (0x1000u64, 0x2000u64, 0x1100u64, 0x1200u64);
    let empty = |i: usize| 0x1000_0000 + 0x400 * i as u64;
    let base = |i: usize| 0x2000_0000 + 0x100 * i as u64;
    let entry = |i: usize| 0x3000_0000 + 0x100 * i as u64;
    let list = |a: u64, z: u64| dna.emit("ListBase", &[("first", V::P(a)), ("last", V::P(z))]);
    b.add(
        "GLOB",
        "FileGlobal",
        0x900,
        &[("curscene", V::P(scene)), ("cur_view_layer", V::P(vl))],
    );
    let sc = dna.emit("ID", &[("name", V::S("SCScene"))]);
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
            ("object_bases", V::B(&list(base(0), base(n - 1)))),
            ("layer_collections", V::B(&list(lc, lc))),
        ],
    );
    b.add(
        "DATA",
        "LayerCollection",
        lc,
        &[("collection", V::P(master))],
    );
    for i in 0..n {
        let next = if i + 1 < n { base(i + 1) } else { 0 };
        b.add(
            "DATA",
            "Base",
            base(i),
            &[("next", V::P(next)), ("object", V::P(empty(i)))],
        );
    }
    let gr = dna.emit("ID", &[("name", V::S("GRScene Collection"))]);
    b.add(
        "GR",
        "Collection",
        master,
        &[
            ("id", V::B(&gr)),
            ("gobject", V::B(&list(entry(0), entry(n - 1)))),
        ],
    );
    for i in 0..n {
        let next = if i + 1 < n { entry(i + 1) } else { 0 };
        b.add(
            "DATA",
            "CollectionObject",
            entry(i),
            &[("next", V::P(next)), ("ob", V::P(empty(i)))],
        );
    }
    let unit = [
        1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    let shown = |i: usize| {
        let distinct = if shared.is_some() { i % 1000 } else { 0 };
        0x4000_0000 + 0x1000 * distinct as u64
    };
    for i in 0..n {
        let id = dna.emit("ID", &[("name", V::S("OBEmpty"))]);
        b.add(
            "OB",
            "Object",
            empty(i),
            &[
                ("id", V::B(&id)),
                ("type", V::I(0)),
                ("transflag", V::I(1 << 8)),
                ("dup_group", V::P(shown(i))),
                ("loc", V::Fs(&[(i % 100) as f32, (i / 100) as f32, 0.0])),
                ("size", V::Fs(&[1.0, 1.0, 1.0])),
                ("dscale", V::Fs(&[1.0, 1.0, 1.0])),
                ("quat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
                ("dquat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
                ("parentinv", V::Fs(&unit)),
                ("rotmode", V::I(1)),
            ],
        );
    }
    let (member, child) = (0x5000_0000u64, 0x6000_0000u64);
    let add_collection = |b: &mut Blend, at: u64, objects: &[u64], children: &[u64]| {
        let id = dna.emit("ID", &[("name", V::S("GRPart"))]);
        let objects_list = if objects.is_empty() {
            list(0, 0)
        } else {
            list(at + 0x80, at + 0x80 + 0x100 * (objects.len() as u64 - 1))
        };
        let children_list = if children.is_empty() {
            list(0, 0)
        } else {
            list(at + 0x40, at + 0x40)
        };
        b.add(
            "GR",
            "Collection",
            at,
            &[
                ("id", V::B(&id)),
                ("gobject", V::B(&objects_list)),
                ("children", V::B(&children_list)),
            ],
        );
        if let Some(&c) = children.first() {
            b.add(
                "DATA",
                "CollectionChild",
                at + 0x40,
                &[("collection", V::P(c))],
            );
        }
        for (k, &ob) in objects.iter().enumerate() {
            let next = if k + 1 < objects.len() {
                at + 0x80 + 0x100 * (k as u64 + 1)
            } else {
                0
            };
            b.add(
                "DATA",
                "CollectionObject",
                at + 0x80 + 0x100 * k as u64,
                &[("next", V::P(next)), ("ob", V::P(ob))],
            );
        }
    };
    match shared {
        None => {
            // One collection holding one triangle object.
            let id = dna.emit("ID", &[("name", V::S("OBTriangle"))]);
            b.add(
                "OB",
                "Object",
                member,
                &[
                    ("id", V::B(&id)),
                    ("type", V::I(1)),
                    ("data", V::P(0x7000_0000)),
                    ("size", V::Fs(&[1.0, 1.0, 1.0])),
                    ("dscale", V::Fs(&[1.0, 1.0, 1.0])),
                    ("quat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
                    ("dquat", V::Fs(&[1.0, 0.0, 0.0, 0.0])),
                    ("parentinv", V::Fs(&unit)),
                    ("rotmode", V::I(1)),
                ],
            );
            add_mesh(
                &mut b,
                Layout::Attributes,
                "Tri",
                0x7000_0000,
                0x7000_0000,
                &TRIANGLE,
                &[],
            );
            add_collection(&mut b, shown(0), &[member], &[]);
        }
        Some(entries) => {
            // The shared child lists `entries` entries of one object; each of up to a thousand
            // collections has it as its child.
            let id = dna.emit("ID", &[("name", V::S("OBDummy"))]);
            b.add(
                "OB",
                "Object",
                member,
                &[("id", V::B(&id)), ("type", V::I(0))],
            );
            let objects = vec![member; entries];
            add_collection(&mut b, child, &objects, &[]);
            for i in 0..n.min(1000) {
                add_collection(&mut b, shown(i), &[], &[child]);
            }
        }
    }
    b.finish()
}
