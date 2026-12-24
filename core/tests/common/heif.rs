//! HEIC and AVIF files with a turn and a mirror in their item properties (`irot`, `imir`), and the
//! picture they must show.
//!
//! `fixtures/image/heif/<codec>-<part>.bin` is a configuration box (`av1C`, `hvcC`) followed by one
//! coded frame of [`colour`]'s blocks: `whole` is the picture, `tile0` to `tile3` are its quarters, row
//! by row, for a file in tiles, as phones write them. Not two tiles: mpv takes the second one of a
//! pair for the enhancement layer of the first, and such a picture sometimes never shows. Made with
//! FFmpeg (libaom, x265), BT.709 with sRGB's curve.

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
    data: Vec<u8>,
    /// Numbers of the properties, from 1.
    properties: Vec<u8>,
}

/// A file with the picture whole, or as two rows of two `tiles` that belong to a `grid` item.
pub fn heif(codec: Codec, tiles: bool, turned: Turned) -> Vec<u8> {
    coloured_heif(codec, tiles, turned, None)
}

/// The same with a colour box (`colr`) of this content.
pub fn coloured_heif(codec: Codec, tiles: bool, turned: Turned, colr: Option<&[u8]>) -> Vec<u8> {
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
    let (items, primary) = if tiles {
        let coded: Vec<(u8, Vec<u8>)> = names[1..].iter().map(|n| coded(n)).collect();
        properties.push(ispe(STORED.0 / 2, STORED.1 / 2));
        let quarter = properties.len() as u8;
        let [w, h] = [STORED.0, STORED.1].map(|v| (v as u16).to_be_bytes());
        let mut items: Vec<Item> = (1..)
            .zip(coded)
            .map(|(id, (config, data))| Item {
                id,
                kind: *item_kind,
                data,
                properties: [vec![quarter, config], of_tiles.clone()].concat(),
            })
            .collect();
        items.push(Item {
            id: 5,
            kind: *b"grid",
            // Rows and columns, less one.
            data: [&[0, 0, 1, 1], w.as_slice(), &h].concat(),
            properties: [vec![1], orientation].concat(),
        });
        // The first quarter stands for the thumbnail of a phone: a picture of the same shape that mpv
        // lists before the whole one.
        let thumbnail = Item {
            id: 6,
            kind: *item_kind,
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
            data,
            properties: [vec![1, config], orientation].concat(),
        };
        (vec![whole], 1)
    };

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
            iinf.extend(full(
                b"infe",
                2,
                0,
                &[id.as_slice(), &[0, 0], &item.kind, &[0]].concat(),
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
        let iref = if tiles {
            let tiles = bx(b"dimg", &[0, 5, 0, 4, 0, 1, 0, 2, 0, 3, 0, 4]);
            let thumbnail = bx(b"thmb", &[0, 6, 0, 1, 0, 5]);
            full(b"iref", 0, 0, &[tiles, thumbnail].concat())
        } else {
            Vec::new()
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
