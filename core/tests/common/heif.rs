//! HEIC and AVIF files with a turn and a mirror in their item properties (`irot`, `imir`), and the
//! picture they must show.
//!
//! `fixtures/image/heif/<codec>-<part>.bin` is a configuration box (`av1C`, `hvcC`) followed by one
//! coded frame of [`colour`]'s blocks: `whole` is the picture, `tile0` to `tile3` are its quarters, row
//! by row, for a file in tiles, as phones write them. Not two tiles: mpv takes the second one of a
//! pair for the enhancement layer of the first, and such a picture sometimes never shows. Made with
//! FFmpeg (libaom, x265), BT.709 with sRGB's curve.
//!
//! `hevc-map.bin` (300x200, left half 0, right half 255) and `hevc-map-dark.bin`,
//! `hevc-map-bright.bin` (150x100, its quarters) are gain maps: lossless monochrome HEVC, full range.

pub const STORED: (u32, u32) = (1200, 800);
/// The side of a block of one colour.
pub const BLOCK: u32 = 100;

fn colour(column: u32, row: u32) -> [u8; 3] {
    [
        (column * 53 + row * 97 + 30) % 200 + 30,
        (column * 131 + row * 29 + 90) % 200 + 30,
        (column * 17 + row * 151 + 150) % 200 + 30,
    ]
    .map(|v| v as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Av1,
    Hevc,
}

/// What the two properties say: quarter turns to the left, then the mirror.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turned {
    pub left_turns: u8,
    /// `Some(0)`: top and bottom change places; `Some(1)`: left and right.
    pub mirror: Option<u8>,
}

impl Turned {
    pub fn all() -> impl Iterator<Item = Turned> {
        (0..4).flat_map(|left_turns| {
            [None, Some(0), Some(1)].map(|mirror| Turned { left_turns, mirror })
        })
    }

    /// The picture as it must be seen.
    pub fn seen(self) -> image::RgbImage {
        let (mut w, mut h) = STORED;
        if self.left_turns % 2 == 1 {
            std::mem::swap(&mut w, &mut h);
        }
        image::RgbImage::from_fn(w, h, |x, y| {
            // From the picture on screen back to the stored one: the mirror was made last.
            let (mut x, mut y) = match self.mirror {
                Some(0) => (x, h - 1 - y),
                Some(_) => (w - 1 - x, y),
                None => (x, y),
            };
            let (mut width, mut height) = (w, h);
            for _ in 0..self.left_turns {
                // A turn to the right of a picture `height` high.
                (x, y) = (height - 1 - y, x);
                std::mem::swap(&mut width, &mut height);
            }
            image::Rgb(colour(x / BLOCK, y / BLOCK))
        })
    }
}

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(payload);
    out
}

fn full(kind: &[u8; 4], version: u8, flags: u8, payload: &[u8]) -> Vec<u8> {
    bx(kind, &[&[version, 0, 0, flags], payload].concat())
}

struct Item {
    id: u16,
    kind: [u8; 4],
    /// The content type of a `mime` item.
    mime: Option<&'static str>,
    data: Vec<u8>,
    /// Numbers of the properties, from 1.
    properties: Vec<u8>,
}

/// The size of the gain map.
pub const MAP: (u32, u32) = (300, 200);
/// The name Apple gives the gain map in its `auxC` property.
pub const APPLE_GAIN_MAP: &str = "urn:com:apple:photo:2020:aux:hdrgainmap";

/// Where the headroom of the gain map is written.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Headroom {
    /// In the XMP of an item that describes the map.
    Xmp(f32),
    /// In the MakerNote of the photo: the two numbers Apple's formula makes 8 from.
    MakerNote,
    None,
}

/// An auxiliary picture as an iPhone writes its gain map: turned like the picture.
#[derive(Debug, Clone, Copy)]
pub struct GainMap {
    /// Put together from four tiles.
    pub grid: bool,
    pub headroom: Headroom,
    /// The `auxl` reference that ties it to the picture.
    pub referenced: bool,
    /// What its `auxC` property calls it.
    pub name: &'static str,
    /// The size its `ispe` property gives.
    pub size: (u32, u32),
    /// The content of a colour box (`colr`) of the picture.
    pub colr: Option<&'static [u8]>,
    /// A depth picture is beside it.
    pub depth: bool,
}

impl Default for GainMap {
    fn default() -> Self {
        Self {
            grid: false,
            headroom: Headroom::Xmp(8.0),
            referenced: true,
            name: APPLE_GAIN_MAP,
            size: MAP,
            colr: None,
            depth: false,
        }
    }
}

/// An EXIF block whose Apple MakerNote gives the headroom 8: tag 0x21 is 1, tag 0x30 is 0.
fn maker_note_exif() -> Vec<u8> {
    let entry = |tag: u16, kind: u16, count: u32, value: u32| {
        [
            tag.to_be_bytes().as_slice(),
            &kind.to_be_bytes(),
            &count.to_be_bytes(),
            &value.to_be_bytes(),
        ]
        .concat()
    };
    // Two signed rationals behind the entries, at offsets from the start of the note.
    let data_at = 14 + 2 + 2 * 12 + 4;
    let note = [
        b"Apple iOS\0\0\x01MM".as_slice(),
        &2u16.to_be_bytes(),
        &entry(0x21, 10, 1, data_at),
        &entry(0x30, 10, 1, data_at + 8),
        &[0; 4],
        &[0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1],
    ]
    .concat();
    let ifd = |tag, kind, count, value| {
        [&[0, 1], entry(tag, kind, count, value).as_slice(), &[0; 4]].concat()
    };
    // IFD0 at 8 leads to the EXIF IFD at 26, whose maker note starts at 44.
    let tiff = [
        b"MM\0*".as_slice(),
        &8u32.to_be_bytes(),
        &ifd(0x8769, 4, 1, 26),
        &ifd(0x927C, 7, note.len() as u32, 44),
        &note,
    ]
    .concat();
    // The item says first how far into it the TIFF starts.
    [&[0; 4], tiff.as_slice()].concat()
}

/// A file with the picture whole, or as two rows of two `tiles` that belong to a `grid` item.
pub fn heif(codec: Codec, tiles: bool, turned: Turned) -> Vec<u8> {
    coloured_heif(codec, tiles, turned, None)
}

/// The same with a colour box (`colr`) of this content.
pub fn coloured_heif(codec: Codec, tiles: bool, turned: Turned, colr: Option<&[u8]>) -> Vec<u8> {
    build(codec, tiles, turned, colr, None)
}

/// An HEVC file with a gain map.
pub fn gain_map_heif(tiles: bool, turned: Turned, map: GainMap) -> Vec<u8> {
    build(Codec::Hevc, tiles, turned, map.colr, Some(map))
}

fn build(
    codec: Codec,
    tiles: bool,
    turned: Turned,
    colr: Option<&[u8]>,
    map: Option<GainMap>,
) -> Vec<u8> {
    let (item_kind, brand, names): (&[u8; 4], &[u8; 4], [&[u8]; 5]) = match codec {
        Codec::Av1 => (
            b"av01",
            b"avif",
            [
                include_bytes!("../fixtures/image/heif/av1-whole.bin"),
                include_bytes!("../fixtures/image/heif/av1-tile0.bin"),
                include_bytes!("../fixtures/image/heif/av1-tile1.bin"),
                include_bytes!("../fixtures/image/heif/av1-tile2.bin"),
                include_bytes!("../fixtures/image/heif/av1-tile3.bin"),
            ],
        ),
        Codec::Hevc => (
            b"hvc1",
            b"heic",
            [
                include_bytes!("../fixtures/image/heif/hevc-whole.bin"),
                include_bytes!("../fixtures/image/heif/hevc-tile0.bin"),
                include_bytes!("../fixtures/image/heif/hevc-tile1.bin"),
                include_bytes!("../fixtures/image/heif/hevc-tile2.bin"),
                include_bytes!("../fixtures/image/heif/hevc-tile3.bin"),
            ],
        ),
    };
    let split = |bytes: &[u8]| {
        let size = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        (bytes[..size].to_vec(), bytes[size..].to_vec())
    };
    let ispe = |w: u32, h: u32| full(b"ispe", 0, 0, &[w.to_be_bytes(), h.to_be_bytes()].concat());

    let mut properties = vec![ispe(STORED.0, STORED.1)];
    let mut orientation = Vec::new();
    // Phones give the colours to the tiles as well as to the picture.
    let mut of_tiles = Vec::new();
    if let Some(colr) = colr {
        properties.push(bx(b"colr", colr));
        of_tiles.push(properties.len() as u8);
        orientation.push(properties.len() as u8);
    }
    if turned.left_turns > 0 {
        properties.push(bx(b"irot", &[turned.left_turns]));
        orientation.push(properties.len() as u8);
    }
    if let Some(axis) = turned.mirror {
        properties.push(bx(b"imir", &[axis]));
        orientation.push(properties.len() as u8);
    }
    let mut coded = |bytes: &[u8]| {
        let (config, data) = split(bytes);
        properties.push(config);
        (properties.len() as u8, data)
    };
    let (mut items, primary) = if tiles {
        let coded: Vec<(u8, Vec<u8>)> = names[1..].iter().map(|n| coded(n)).collect();
        properties.push(ispe(STORED.0 / 2, STORED.1 / 2));
        let quarter = properties.len() as u8;
        let [w, h] = [STORED.0, STORED.1].map(|v| (v as u16).to_be_bytes());
        let mut items: Vec<Item> = (1..)
            .zip(coded)
            .map(|(id, (config, data))| Item {
                id,
                kind: *item_kind,
                mime: None,
                data,
                properties: [vec![quarter, config], of_tiles.clone()].concat(),
            })
            .collect();
        items.push(Item {
            id: 5,
            kind: *b"grid",
            mime: None,
            // Rows and columns, less one.
            data: [&[0, 0, 1, 1], w.as_slice(), &h].concat(),
            properties: [vec![1], orientation.clone()].concat(),
        });
        // The first quarter stands for the thumbnail of a phone: a picture of the same shape that mpv
        // lists before the whole one.
        let thumbnail = Item {
            id: 6,
            kind: *item_kind,
            mime: None,
            data: items[0].data.clone(),
            properties: items[0].properties.clone(),
        };
        items.push(thumbnail);
        (items, 5u16)
    } else {
        let (config, data) = coded(names[0]);
        let whole = Item {
            id: 1,
            kind: *item_kind,
            mime: None,
            data,
            properties: [vec![1, config], orientation.clone()].concat(),
        };
        (vec![whole], 1)
    };

    // References besides those of the picture in tiles: from, type, to.
    let mut references: Vec<(&[u8; 4], u16, Vec<u16>)> = Vec::new();
    if let Some(map) = map {
        properties.push(full(b"auxC", 0, 0, &[map.name.as_bytes(), &[0]].concat()));
        let auxiliary = properties.len() as u8;
        properties.push(ispe(map.size.0, map.size.1));
        let size = properties.len() as u8;
        // The turn and the mirror are the picture's.
        let turn = orientation.clone();
        let mut coded = |bytes: &[u8]| {
            let (config, data) = split(bytes);
            properties.push(config);
            (properties.len() as u8, data)
        };
        if map.grid {
            // A map of the size of the picture is made of the picture's own tiles: what it shows
            // is their luma.
            let (quarters, whole) = if map.size == STORED {
                // Left and right change places, so that the plane is not the colour.
                ([names[2], names[1], names[4], names[3]], STORED)
            } else {
                let dark: &[u8] = include_bytes!("../fixtures/image/heif/hevc-map-dark.bin");
                let bright: &[u8] = include_bytes!("../fixtures/image/heif/hevc-map-bright.bin");
                ([dark, bright, dark, bright], MAP)
            };
            let quarters = quarters.map(&mut coded);
            properties.push(ispe(whole.0 / 2, whole.1 / 2));
            let quarter = properties.len() as u8;
            for (id, (config, data)) in (8..).zip(quarters) {
                items.push(Item {
                    id,
                    kind: *b"hvc1",
                    mime: None,
                    data,
                    properties: vec![quarter, config],
                });
            }
            let [w, h] = [whole.0, whole.1].map(|v| (v as u16).to_be_bytes());
            items.push(Item {
                id: 7,
                kind: *b"grid",
                mime: None,
                data: [&[0, 0, 1, 1], w.as_slice(), &h].concat(),
                properties: [vec![size, auxiliary], turn].concat(),
            });
            references.push((b"dimg", 7, vec![8, 9, 10, 11]));
        } else {
            let (config, data) = coded(include_bytes!("../fixtures/image/heif/hevc-map.bin"));
            items.push(Item {
                id: 7,
                kind: *b"hvc1",
                mime: None,
                data,
                properties: [vec![size, config, auxiliary], turn].concat(),
            });
        }
        if map.referenced {
            references.push((b"auxl", 7, vec![primary]));
        }
        match map.headroom {
            Headroom::Xmp(headroom) => {
                let xmp = format!(
                    "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description \
                     HDRGainMap:HDRGainMapVersion=\"65536\" \
                     HDRGainMap:HDRGainMapHeadroom=\"{headroom}\"/></rdf:RDF></x:xmpmeta>"
                );
                items.push(Item {
                    id: 12,
                    kind: *b"mime",
                    mime: Some("application/rdf+xml"),
                    data: xmp.into_bytes(),
                    properties: Vec::new(),
                });
                references.push((b"cdsc", 12, vec![7]));
            }
            Headroom::MakerNote => {
                items.push(Item {
                    id: 13,
                    kind: *b"Exif",
                    mime: None,
                    data: maker_note_exif(),
                    properties: Vec::new(),
                });
                references.push((b"cdsc", 13, vec![primary]));
            }
            Headroom::None => {}
        }
        if map.depth {
            let name = b"urn:mpeg:hevc:2015:auxid:2\0";
            properties.push(full(b"auxC", 0, 0, name));
            let depth = properties.len() as u8;
            let data = items[0].data.clone();
            let mut of_depth = items[0].properties.clone();
            of_depth.push(depth);
            items.push(Item {
                id: 14,
                kind: *b"hvc1",
                mime: None,
                data,
                properties: of_depth,
            });
            references.push((b"auxl", 14, vec![primary]));
        }
    }

    let ftyp = bx(
        b"ftyp",
        &[brand.as_slice(), &[0; 4], brand, b"mif1", b"miaf"].concat(),
    );
    let count = (items.len() as u16).to_be_bytes();
    let meta = |data_at: usize| {
        let mut iinf = count.to_vec();
        let mut iloc = [&[0x44, 0], count.as_slice()].concat();
        let mut ipma = [&[0, 0], count.as_slice()].concat();
        let mut at = data_at;
        for item in &items {
            let id = item.id.to_be_bytes();
            let mime = item
                .mime
                .map(|m| [m.as_bytes(), &[0]].concat())
                .unwrap_or_default();
            iinf.extend(full(
                b"infe",
                2,
                0,
                &[id.as_slice(), &[0, 0], &item.kind, &[0], &mime].concat(),
            ));
            // No construction method, one extent.
            iloc.extend([id.as_slice(), &[0, 0, 0, 1]].concat());
            iloc.extend((at as u32).to_be_bytes());
            iloc.extend((item.data.len() as u32).to_be_bytes());
            at += item.data.len();
            ipma.extend(id);
            ipma.push(item.properties.len() as u8);
            ipma.extend(item.properties.iter().map(|p| p | 0x80));
        }
        let iprp = [
            bx(b"ipco", &properties.concat()),
            full(b"ipma", 0, 0, &ipma),
        ]
        .concat();
        let reference = |kind: &[u8; 4], from: u16, to: &[u16]| {
            let numbers = [from, to.len() as u16]
                .into_iter()
                .chain(to.iter().copied());
            bx(
                kind,
                &numbers.flat_map(u16::to_be_bytes).collect::<Vec<u8>>(),
            )
        };
        let mut all = Vec::new();
        if tiles {
            all.extend(reference(b"dimg", 5, &[1, 2, 3, 4]));
            all.extend(reference(b"thmb", 6, &[5]));
        }
        for (kind, from, to) in &references {
            all.extend(reference(kind, *from, to));
        }
        let iref = if all.is_empty() {
            Vec::new()
        } else {
            full(b"iref", 0, 0, &all)
        };
        let hdlr = full(
            b"hdlr",
            0,
            0,
            &[&[0; 4], b"pict".as_slice(), &[0; 13]].concat(),
        );
        let boxes = [
            hdlr,
            full(b"pitm", 0, 0, &primary.to_be_bytes()),
            full(b"iloc", 0, 0, &iloc),
            full(b"iinf", 0, 0, &iinf),
            iref,
            bx(b"iprp", &iprp),
        ];
        full(b"meta", 0, 0, &boxes.concat())
    };
    let data_at = ftyp.len() + meta(0).len() + 8;
    let data: Vec<u8> = items.iter().flat_map(|i| i.data.clone()).collect();
    [ftyp, meta(data_at), bx(b"mdat", &data)].concat()
}
