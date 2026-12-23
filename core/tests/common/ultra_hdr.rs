//! A synthetic photo with a gain map, built from two small JPEGs: the base picture, a gain map with
//! the numbers of Ultra HDR in its XMP, and the index of pictures (MPF) that says where the second
//! one is. Shared by the unit tests of the HDR code and the integration tests with libmpv.

use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;

/// Where the gain map is announced, besides the index of pictures.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Announce {
    /// Only the MPF index.
    Mpf,
    /// Only the `Container:Directory` of the primary picture's XMP.
    Directory,
}

/// The numbers of the gain map and where they are written.
#[derive(Clone)]
pub enum Numbers {
    /// `hdrgm:` XMP in the gain map picture.
    Xmp {
        min: f32,
        max: f32,
        capacity_min: f32,
        capacity_max: f32,
    },
    /// Raw ISO 21496-1 block (the payload after the namespace) in the gain map picture.
    Iso(Vec<u8>),
}

pub struct Photo {
    pub width: u32,
    pub height: u32,
    /// The base picture's pixel at (x, y).
    pub base: Box<dyn Fn(u32, u32) -> [u8; 3]>,
    pub map_width: u32,
    pub map_height: u32,
    /// The gain map's value at (x, y).
    pub map: Box<dyn Fn(u32, u32) -> u8>,
    pub numbers: Numbers,
    pub announce: Announce,
    /// EXIF orientation written in the base picture (1 writes none).
    pub orientation: u8,
    /// The ICC profile of the base picture.
    pub icc: Option<Vec<u8>>,
    /// Bytes put after the gain map (the clip of a motion photo).
    pub trailer: Vec<u8>,
    /// More attributes of the XMP of the base picture (the marks of a motion photo).
    pub primary_attributes: String,
}

impl Photo {
    /// A flat grey picture with a flat bright map: the numbers are easy to calculate by hand.
    pub fn flat(base: u8, map: u8, numbers: Numbers) -> Photo {
        Photo {
            width: 64,
            height: 48,
            base: Box::new(move |_, _| [base; 3]),
            map_width: 16,
            map_height: 12,
            map: Box::new(move |_, _| map),
            numbers,
            announce: Announce::Mpf,
            orientation: 1,
            icc: None,
            trailer: Vec::new(),
            primary_attributes: String::new(),
        }
    }
}

const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, marker];
    v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    v.extend_from_slice(payload);
    v
}

fn encode(width: u32, height: u32, data: &[u8], colour: ExtendedColorType) -> Vec<u8> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 100)
        .encode(data, width, height, colour)
        .unwrap();
    out
}

/// `jpeg` with `segments` right after its start marker.
fn with_segments(jpeg: &[u8], segments: &[Vec<u8>]) -> Vec<u8> {
    [&jpeg[..2], &segments.concat(), &jpeg[2..]].concat()
}

fn exif_orientation(orientation: u8) -> Vec<u8> {
    let tiff = [
        b"MM\0\x2A\0\0\0\x08".as_slice(),
        &[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0],
        &[0; 4],
    ]
    .concat();
    segment(0xE1, &[b"Exif\0\0".as_slice(), &tiff].concat())
}

fn xmp(attributes: &str, inside: &str) -> Vec<u8> {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description {attributes}>{inside}\
         </rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    segment(0xE1, &[XMP_HEADER, xml.as_bytes()].concat())
}

/// The APP2 segment of an index of two pictures: the first from 0, the second `offset` bytes after
/// the TIFF header of the index.
fn mpf(first_len: u32, second_len: u32, offset: u32) -> Vec<u8> {
    let mut t = b"MM\0\x2A\0\0\0\x08".to_vec();
    t.extend_from_slice(&3u16.to_be_bytes());
    // The three tags a camera writes, as FFmpeg's `jpeg_mpf` demuxer wants them: the version, the
    // number of pictures and the entries (type UNDEFINED, 32 bytes, stored after the IFD:
    // 8 + 2 + 3 * 12 + 4).
    t.extend_from_slice(&[0xB0, 0x00, 0, 7, 0, 0, 0, 4]);
    t.extend_from_slice(b"0100");
    t.extend_from_slice(&[0xB0, 0x01, 0, 4, 0, 0, 0, 1]);
    t.extend_from_slice(&2u32.to_be_bytes());
    for field in [0xB002u16, 7] {
        t.extend_from_slice(&field.to_be_bytes());
    }
    t.extend_from_slice(&32u32.to_be_bytes());
    t.extend_from_slice(&50u32.to_be_bytes());
    t.extend_from_slice(&0u32.to_be_bytes());
    for (attribute, size, at) in [
        (0x0003_0000u32, first_len, 0),
        (0x0000_0000, second_len, offset),
    ] {
        for field in [attribute, size, at] {
            t.extend_from_slice(&field.to_be_bytes());
        }
        t.extend_from_slice(&[0; 4]);
    }
    segment(0xE2, &[b"MPF\0".as_slice(), &t].concat())
}

fn icc_segment(profile: &[u8]) -> Vec<u8> {
    segment(
        0xE2,
        &[b"ICC_PROFILE\0\x01\x01".as_slice(), profile].concat(),
    )
}

fn map_picture(p: &Photo) -> Vec<u8> {
    let mut data = Vec::new();
    for y in 0..p.map_height {
        for x in 0..p.map_width {
            data.push((p.map)(x, y));
        }
    }
    let jpeg = encode(p.map_width, p.map_height, &data, ExtendedColorType::L8);
    match &p.numbers {
        Numbers::Xmp {
            min,
            max,
            capacity_min,
            capacity_max,
        } => with_segments(
            &jpeg,
            &[xmp(
                &format!(
                    "hdrgm:Version=\"1.0\" hdrgm:GainMapMin=\"{min}\" hdrgm:GainMapMax=\"{max}\" \
                     hdrgm:Gamma=\"1\" hdrgm:OffsetSDR=\"0\" hdrgm:OffsetHDR=\"0\" \
                     hdrgm:HDRCapacityMin=\"{capacity_min}\" hdrgm:HDRCapacityMax=\"{capacity_max}\" \
                     hdrgm:BaseRenditionIsHDR=\"False\""
                ),
                "",
            )],
        ),
        Numbers::Iso(block) => with_segments(
            &jpeg,
            &[segment(
                0xE2,
                &[b"urn:iso:std:iso:ts:21496:-1\0".as_slice(), block].concat(),
            )],
        ),
    }
}

/// The photo as the bytes of a file.
pub fn build(p: &Photo) -> Vec<u8> {
    let mut data = Vec::new();
    for y in 0..p.height {
        for x in 0..p.width {
            data.extend_from_slice(&(p.base)(x, y));
        }
    }
    let base = encode(p.width, p.height, &data, ExtendedColorType::Rgb8);
    let map = map_picture(p);
    let primary_attributes = format!("hdrgm:Version=\"1.0\" {}", p.primary_attributes);
    let mut segments = Vec::new();
    if p.orientation != 1 {
        segments.push(exif_orientation(p.orientation));
    }
    match p.announce {
        Announce::Mpf => {
            segments.push(xmp(&primary_attributes, ""));
            segments.push(mpf(0, map.len() as u32, 0));
        }
        Announce::Directory => segments.push(xmp(
            &primary_attributes,
            &format!(
                "<Container:Directory><rdf:Seq>\
                 <rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Semantic=\"Primary\" \
                 Item:Mime=\"image/jpeg\"/></rdf:li>\
                 <rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Semantic=\"GainMap\" \
                 Item:Mime=\"image/jpeg\" Item:Length=\"{}\"/></rdf:li>\
                 </rdf:Seq></Container:Directory>",
                map.len()
            ),
        )),
    }
    if let Some(icc) = &p.icc {
        segments.push(icc_segment(icc));
    }
    let mut primary = with_segments(&base, &segments);
    if p.announce == Announce::Mpf {
        // The index holds the length of the first picture and where the second starts, counted
        // from the TIFF header of the index: both are known only now.
        let tiff_at = primary
            .windows(4)
            .position(|w| w == b"MPF\0")
            .expect("the index is there")
            + 4;
        let (len, offset) = (primary.len() as u32, (primary.len() - tiff_at) as u32);
        // Entries start at 50; each holds attributes, size, offset and two dependents.
        primary[tiff_at + 54..tiff_at + 58].copy_from_slice(&len.to_be_bytes());
        primary[tiff_at + 74..tiff_at + 78].copy_from_slice(&offset.to_be_bytes());
    }
    [primary, map, p.trailer.clone()].concat()
}

/// A matrix profile with the colorants of Display P3 (D50 adapted) and an sRGB-like curve, just
/// enough for [`lanterna_core`] to read the primaries.
pub fn display_p3_profile() -> Vec<u8> {
    let fixed = |v: f64| ((v * 65_536.0).round() as i32).to_be_bytes();
    let xyz = |x: f64, y: f64, z: f64| {
        [b"XYZ \0\0\0\0".as_slice(), &fixed(x), &fixed(y), &fixed(z)].concat()
    };
    let tags = [
        (b"rXYZ", xyz(0.5151, 0.2412, -0.0011)),
        (b"gXYZ", xyz(0.2920, 0.6922, 0.0419)),
        (b"bXYZ", xyz(0.1571, 0.0666, 0.7841)),
    ];
    let table_len = 4 + tags.len() * 12;
    let mut profile = vec![0u8; 128];
    profile[16..20].copy_from_slice(b"RGB ");
    profile[20..24].copy_from_slice(b"XYZ ");
    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    for (name, bytes) in &tags {
        table.extend_from_slice(*name);
        table.extend_from_slice(&((128 + table_len + data.len()) as u32).to_be_bytes());
        table.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        data.extend_from_slice(bytes);
    }
    profile.extend_from_slice(&table);
    profile.extend_from_slice(&data);
    let total = profile.len() as u32;
    profile[..4].copy_from_slice(&total.to_be_bytes());
    profile
}
