//! What mpv does not get from a HEIC or AVIF file: the turn and the mirror of the main picture (the item
//! properties `irot` and `imir`; the orientation in the EXIF block only informs and is not read),
//! for one in tiles its colours (`colr`), and which of its pictures is an iPhone's HDR gain map.

use std::io::{Read, Seek};

use crate::common::binary::bmff::{BoxHdr, children, mem_boxes};
use crate::common::binary::bytes::{be16, be32};
use crate::common::binary::read_at;
use crate::image::edit::{ColorSpace, Transfer};

pub(super) mod items;

/// Boxes looked at in one list.
const MAX_BOXES: usize = 4096;
/// A list of items or of their properties is never read past this size.
const MAX_LIST: u64 = 1024 * 1024;

/// What the `auxC` property of an iPhone's gain map calls it.
pub(crate) const APPLE_GAIN_MAP: &[u8] = b"urn:com:apple:photo:2020:aux:hdrgainmap";
/// Auxiliary pictures of the main one that are looked at.
const MAX_AUXILIARY: usize = 16;
/// How much the shape of a gain map may differ from the shape of its picture.
const MAX_SHAPE_DIFFERENCE: f64 = 0.02;

/// How far a number of a profile's matrix may be from the one of the space it is taken for.
const SAME_MATRIX: f32 = 0.01;

/// The colours of a picture in tiles, as the code points of ITU-T H.273; 2 is "not said".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileColours {
    pub primaries: u8,
    pub transfer: u8,
}

impl TileColours {
    const NOT_SAID: Self = Self {
        primaries: 2,
        transfer: 2,
    };

    /// The code points of an ICC profile that is one of sRGB or Display P3; mpv's filter can name no
    /// other space a profile may describe.
    fn of_profile(icc: &[u8]) -> Self {
        let Ok(space) = ColorSpace::from_icc(icc) else {
            return Self::NOT_SAID;
        };
        if space.transfer() != Transfer::Srgb {
            return Self::NOT_SAID;
        }
        let is = |known: ColorSpace| {
            let (a, b) = (space.to_srgb(), known.to_srgb());
            let mut pairs = a.as_flattened().iter().zip(b.as_flattened());
            pairs.all(|(a, b)| (a - b).abs() < SAME_MATRIX)
        };
        let primaries = if is(ColorSpace::srgb()) {
            1
        } else if is(ColorSpace::display_p3()) {
            12
        } else {
            return Self::NOT_SAID;
        };
        Self {
            primaries,
            transfer: 13,
        }
    }

    /// mpv's name of the primaries.
    pub(crate) const fn primaries_name(self) -> Option<&'static str> {
        Some(match self.primaries {
            1 => "bt.709",
            5 => "bt.601-625",
            6 | 7 => "bt.601-525",
            9 => "bt.2020",
            11 => "dci-p3",
            12 => "display-p3",
            _ => return None,
        })
    }

    /// mpv's name of the transfer curve.
    const fn gamma_name(self) -> Option<&'static str> {
        Some(match self.transfer {
            1 | 6 | 14 | 15 => "bt.1886",
            4 => "gamma2.2",
            5 => "gamma2.8",
            8 => "linear",
            13 => "srgb",
            16 => "pq",
            18 => "hlg",
            _ => return None,
        })
    }

    /// mpv's filter that says the turn of the picture, in degrees, and its colours. What is not said
    /// gets the defaults a whole picture without tags gets.
    pub(crate) fn filter(self, degrees: u32) -> String {
        let mut filter = format!("format:rotate={degrees}");
        for (option, name) in [
            ("primaries", self.primaries_name()),
            ("gamma", self.gamma_name()),
        ] {
            if let Some(name) = name {
                filter.extend([":", option, "=", name]);
            }
        }
        filter
    }
}

/// What the file says of its main picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Main {
    /// The turn and the mirror as an EXIF orientation.
    pub(super) orientation: u8,
    /// The colours of a picture put together from others (`grid`, `iovl`).
    pub(super) tiles: Option<TileColours>,
}

/// The boxes of `meta`, the main item and the properties of the items.
struct Items {
    boxes: Vec<BoxHdr>,
    primary: u32,
    /// `ipma` and the boxes of `ipco`; empty when they cannot be read.
    ipma: Vec<u8>,
    properties: Vec<BoxHdr>,
}

impl Items {
    fn read<R: Read + Seek>(r: &mut R, len: u64) -> Option<Self> {
        let mut steps = 0;
        let meta = child(r, 0, len, len, &mut steps, b"meta")?;
        // A full box: version and flags come first.
        let boxes = children(
            r,
            meta.content() + 4,
            meta.end(),
            len,
            &mut steps,
            MAX_BOXES,
        );
        let find = |kind: &[u8; 4]| boxes.iter().find(|b| &b.kind == kind);
        let pitm = payload(r, find(b"pitm")?, len)?;
        let primary = match pitm.first()? {
            0 => u32::from(be16(&pitm, 4)?),
            _ => be32(&pitm, 4)?,
        };
        let (ipma, properties) = find(b"iprp")
            .and_then(|b| property_lists(r, b, len, &mut steps))
            .unwrap_or_default();
        Some(Self {
            boxes,
            primary,
            ipma,
            properties,
        })
    }

    /// The content of the box `kind` of `meta`.
    fn content<R: Read + Seek>(&self, r: &mut R, kind: &[u8; 4], len: u64) -> Option<Vec<u8>> {
        payload(r, self.boxes.iter().find(|b| &b.kind == kind)?, len)
    }

    /// The properties the item `id` has, in its order.
    fn of(&self, id: u32) -> Vec<BoxHdr> {
        // Numbers start at 1; 0 stands for none.
        let property = |number: usize| self.properties.get(number.checked_sub(1)?).copied();
        let numbers = numbers_of(&self.ipma, id).unwrap_or_default();
        numbers.into_iter().filter_map(property).collect()
    }
}

/// `None` when the file has no main picture that can be read.
pub(super) fn main_picture<R: Read + Seek>(r: &mut R, len: u64) -> Option<Main> {
    let items = Items::read(r, len)?;
    let id = items.primary;
    let kind = items
        .content(r, b"iinf", len)
        .and_then(|b| item_kind(&b, id));
    let own = items.of(id);
    let tiles = matches!(kind.as_ref(), Some(b"grid" | b"iovl")).then(|| {
        // Older iPhones write the profile on the tiles only.
        let of_tile = |r: &mut R| {
            let iref = items.content(r, b"iref", len)?;
            let tile = items.of(first_tile(&iref, id)?);
            colours(r, &tile, len)
        };
        colours(r, &own, len)
            .or_else(|| of_tile(r))
            .unwrap_or(TileColours::NOT_SAID)
    });
    Some(Main {
        orientation: turn_and_mirror(r, &own, len),
        tiles,
    })
}

/// What the headers say of the main picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shape {
    /// Its stored size.
    pub(super) size: Option<(u32, u32)>,
    /// It has an alpha plane.
    pub(super) alpha: bool,
    /// More than 8 bits for each sample.
    pub(super) deep: bool,
}

/// `None` when the file has no main picture that can be read.
pub(super) fn header<R: Read + Seek>(r: &mut R, len: u64) -> Option<Shape> {
    let items = Items::read(r, len)?;
    let id = items.primary;
    let own = items.of(id);
    let size = stored_size(r, &own, len);
    let iref = items.content(r, b"iref", len);
    let alpha = iref
        .as_deref()
        .and_then(|iref| auxiliary(r, &items, iref, len, &ALPHA_NAMES))
        .is_some();
    // The configuration of the coded picture, or of the first tile of one put together.
    let tile = iref.as_deref().and_then(|iref| first_tile(iref, id));
    let coded = tile.map(|id| items.of(id)).unwrap_or(own);
    let deep = coded.iter().any(|p| {
        let Some(config) = matches!(&p.kind, b"hvcC" | b"av1C")
            .then(|| payload(r, p, len))
            .flatten()
        else {
            return false;
        };
        match &p.kind {
            // The luma depth less 8.
            b"hvcC" => config.get(17).is_some_and(|b| b & 7 > 0),
            // `high_bitdepth`.
            _ => config.get(2).is_some_and(|b| b & 0x40 != 0),
        }
    });
    Some(Shape { size, alpha, deep })
}

/// The first auxiliary picture of the main one that `auxC` calls one of `names`.
fn auxiliary<R: Read + Seek>(
    r: &mut R,
    items: &Items,
    iref: &[u8],
    len: u64,
    names: &[&[u8]],
) -> Option<u32> {
    let mut others = auxiliaries(iref, items.primary).into_iter();
    others.by_ref().take(MAX_AUXILIARY).find(|id| {
        items.of(*id).iter().any(|p| {
            &p.kind == b"auxC"
                && payload(r, p, len).is_some_and(|b| {
                    let name = b.get(4..).and_then(|n| n.split(|b| *b == 0).next());
                    name.is_some_and(|name| names.contains(&name))
                })
        })
    })
}

/// The alpha plane of the main picture, an auxiliary picture of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AlphaItem {
    pub(super) item: u32,
    /// Its turn and mirror as an EXIF orientation.
    pub(super) orientation: u8,
    /// For one put together from tiles, its place among such pictures of the file.
    pub(super) group: Option<usize>,
    /// The colour is stored multiplied by the alpha.
    pub(super) premultiplied: bool,
    /// The file has the tracks of an animation as well.
    pub(super) moving: bool,
}

/// `None` when the main picture has no alpha plane.
pub(super) fn alpha_item<R: Read + Seek>(r: &mut R, len: u64) -> Option<AlphaItem> {
    let items = Items::read(r, len)?;
    let iref = items.content(r, b"iref", len)?;
    let item = auxiliary(r, &items, &iref, len, &ALPHA_NAMES)?;
    let iinf = items.content(r, b"iinf", len)?;
    let put_together = matches!(&item_kind(&iinf, item)?, b"grid" | b"iovl");
    // libmpv lists them as `dimg` does.
    let group = references(&iref, b"dimg")
        .iter()
        .position(|(from, _)| *from == item)
        .filter(|_| put_together);
    let premultiplied = references(&iref, b"prem")
        .iter()
        .any(|(from, to)| *from == items.primary && to.contains(&item));
    let moving = child(r, 0, len, len, &mut 0, b"moov").is_some();
    Some(AlphaItem {
        item,
        orientation: turn_and_mirror(r, &items.of(item), len),
        group,
        premultiplied,
        moving,
    })
}

/// What `auxC` calls an alpha plane.
pub(super) const ALPHA_NAMES: [&[u8]; 2] = [
    b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha",
    b"urn:mpeg:hevc:2015:auxid:1",
];

/// The colours of the main picture as the file describes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PictureColours {
    /// Its ICC profile.
    Profile(Vec<u8>),
    /// The code point of its primaries (ITU-T H.273); 2 is "not said".
    Primaries(u8),
}

/// The HDR gain map an iPhone keeps beside its picture, as an auxiliary picture of the main one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GainMapItem {
    pub(super) item: u32,
    /// Its stored size.
    pub(super) size: (u32, u32),
    /// Whether it is one coded picture, not one put together from tiles.
    pub(super) coded: bool,
    /// The colours of the picture it belongs to.
    pub(super) colours: PictureColours,
}

/// `None` when the file has no gain map, or one that does not fit its picture: another shape, or
/// another turn.
pub(super) fn apple_gain_map<R: Read + Seek>(r: &mut R, len: u64) -> Option<GainMapItem> {
    let items = Items::read(r, len)?;
    let primary = items.primary;
    let iref = items.content(r, b"iref", len)?;
    let item = auxiliary(r, &items, &iref, len, &[APPLE_GAIN_MAP])?;
    let (own, map) = (items.of(primary), items.of(item));
    let size = stored_size(r, &map, len)?;
    let picture = stored_size(r, &own, len)?;
    let shape = |(w, h): (u32, u32)| f64::from(w) / f64::from(h);
    if (shape(size) / shape(picture) - 1.0).abs() > MAX_SHAPE_DIFFERENCE
        || turn_and_mirror(r, &map, len) != turn_and_mirror(r, &own, len)
    {
        return None;
    }
    let iinf = items.content(r, b"iinf", len)?;
    let coded = !matches!(&item_kind(&iinf, item)?, b"grid" | b"iovl");
    // Tiles are told apart from the picture by their size alone.
    if !coded && size == picture {
        return None;
    }
    let tile = first_tile(&iref, primary).map(|id| items.of(id));
    let lists = [Some(&own), tile.as_ref()];
    let colours = lists
        .iter()
        .flatten()
        .find_map(|list| profile_of(r, list, len))
        .map(PictureColours::Profile)
        .unwrap_or_else(|| {
            let code = lists
                .iter()
                .flatten()
                .find_map(|list| colours(r, list, len))
                .map_or(2, |c| c.primaries);
            PictureColours::Primaries(code)
        });
    Some(GainMapItem {
        item,
        size,
        coded,
        colours,
    })
}

/// The width and height the `ispe` of `properties` gives, neither of them 0.
fn stored_size<R: Read + Seek>(r: &mut R, properties: &[BoxHdr], len: u64) -> Option<(u32, u32)> {
    let ispe = payload(r, properties.iter().find(|b| &b.kind == b"ispe")?, len)?;
    let (width, height) = (be32(&ispe, 4)?, be32(&ispe, 8)?);
    (width > 0 && height > 0).then_some((width, height))
}

/// The ICC profile `properties` hold.
fn profile_of<R: Read + Seek>(r: &mut R, properties: &[BoxHdr], len: u64) -> Option<Vec<u8>> {
    properties
        .iter()
        .filter(|b| &b.kind == b"colr")
        .filter_map(|b| payload(r, b, len))
        .find_map(|colr| match colr.split_at_checked(4)? {
            (b"prof" | b"rICC", icc) => Some(icc.to_vec()),
            _ => None,
        })
}

fn child<R: Read + Seek>(
    r: &mut R,
    start: u64,
    end: u64,
    len: u64,
    steps: &mut usize,
    kind: &[u8; 4],
) -> Option<BoxHdr> {
    let boxes = children(r, start, end, len, steps, MAX_BOXES);
    boxes.into_iter().find(|b| &b.kind == kind)
}

fn payload<R: Read + Seek>(r: &mut R, b: &BoxHdr, len: u64) -> Option<Vec<u8>> {
    let size = b.end() - b.content();
    (size <= MAX_LIST)
        .then(|| read_at(r, b.content(), size, len))
        .flatten()
}

/// The type `iinf` gives the item `id`.
fn item_kind(iinf: &[u8], id: u32) -> Option<[u8; 4]> {
    let entries = iinf.get(if *iinf.first()? == 0 { 6 } else { 8 }..)?;
    mem_boxes(entries, MAX_BOXES)
        .into_iter()
        .filter(|(kind, _)| kind == b"infe")
        .find_map(|(_, infe)| {
            let (item, kind_at) = match infe.first()? {
                2 => (u32::from(be16(infe, 4)?), 8),
                3 => (be32(infe, 4)?, 10),
                _ => return None,
            };
            let kind = infe.get(kind_at..kind_at + 4)?;
            (item == id).then(|| kind.try_into().ok()).flatten()
        })
}

/// One entry of `iref`: the item it is from, the items it is to, and how many it says those are.
/// `wide`: the numbers of the items take four bytes.
pub(super) fn reference(entry: &[u8], wide: bool) -> Option<(u32, Vec<u32>, usize)> {
    let number = |at: usize| {
        if wide {
            be32(entry, at)
        } else {
            be16(entry, at).map(u32::from)
        }
    };
    let size = if wide { 4 } else { 2 };
    let count = usize::from(be16(entry, size)?);
    let to = (0..count).map_while(|i| number(size + 2 + i * size));
    Some((number(0)?, to.collect(), count))
}

/// The references of `iref` of the type `kind`: each the item it is from and the items it is to.
fn references(iref: &[u8], kind: &[u8; 4]) -> Vec<(u32, Vec<u32>)> {
    let wide = iref.first().is_some_and(|v| *v != 0);
    mem_boxes(iref.get(4..).unwrap_or_default(), MAX_BOXES)
        .into_iter()
        .filter(|(k, _)| k == kind)
        .filter_map(|(_, entry)| reference(entry, wide).map(|(from, to, _)| (from, to)))
        .collect()
}

/// The first of the items `iref` says the picture `id` is put together from.
fn first_tile(iref: &[u8], id: u32) -> Option<u32> {
    let tiles = references(iref, b"dimg");
    let of_picture = tiles.into_iter().filter(|(from, _)| *from == id);
    of_picture.filter_map(|(_, to)| to.first().copied()).next()
}

/// The auxiliary pictures of the item `id`.
fn auxiliaries(iref: &[u8], id: u32) -> Vec<u32> {
    let all = references(iref, b"auxl").into_iter();
    all.filter(|(_, to)| to.contains(&id))
        .map(|(from, _)| from)
        .collect()
}

/// `ipma`, and the boxes of `ipco` its numbers point at.
fn property_lists<R: Read + Seek>(
    r: &mut R,
    iprp: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<(Vec<u8>, Vec<BoxHdr>)> {
    let parts = children(r, iprp.content(), iprp.end(), len, steps, 16);
    let part = |kind: &[u8; 4]| parts.iter().find(|b| &b.kind == kind);
    let ipma = payload(r, part(b"ipma")?, len)?;
    let ipco = part(b"ipco")?;
    let properties = children(r, ipco.content(), ipco.end(), len, steps, MAX_BOXES);
    Some((ipma, properties))
}

/// The turn and the mirror `properties` ask for, as an EXIF orientation.
fn turn_and_mirror<R: Read + Seek>(r: &mut R, properties: &[BoxHdr], len: u64) -> u8 {
    let (mut left_turns, mut mirror) = (0, None);
    for property in properties {
        if !matches!(&property.kind, b"irot" | b"imir") {
            continue;
        }
        let Some(value) = read_at(r, property.content(), 1, property.end().min(len)) else {
            continue;
        };
        if &property.kind == b"irot" {
            left_turns = value[0] & 3;
        } else {
            mirror = Some(value[0] & 1);
        }
    }
    orientation(left_turns, mirror)
}

/// The colours `properties` say, if they say any: a profile counts before code points.
fn colours<R: Read + Seek>(r: &mut R, properties: &[BoxHdr], len: u64) -> Option<TileColours> {
    let mut said = None;
    for property in properties.iter().filter(|b| &b.kind == b"colr") {
        let Some(colr) = payload(r, property, len) else {
            continue;
        };
        match colr.split_at_checked(4) {
            Some((b"prof" | b"rICC", icc)) => return Some(TileColours::of_profile(icc)),
            Some((b"nclx", points)) => {
                let point = |at| be16(points, at).and_then(|p| u8::try_from(p).ok());
                said = Some(TileColours {
                    primaries: point(0).unwrap_or(2),
                    transfer: point(2).unwrap_or(2),
                });
            }
            _ => {}
        }
    }
    said
}

/// What `ipma` says of one item.
pub(super) struct Association {
    pub(super) item: u32,
    /// Where the count of its properties is written; their numbers follow it.
    pub(super) count_at: usize,
    /// The numbers as written: the first bit says that the property must be understood.
    pub(super) numbers: Vec<u16>,
    /// One past the last byte of the entry.
    pub(super) end: usize,
}

/// The entries of `ipma`, up to the first that is damaged.
pub(super) fn associations(ipma: &[u8]) -> impl Iterator<Item = Association> {
    let header = ipma.first().zip(ipma.get(3)).zip(be32(ipma, 4));
    let ((version, flags), entries) = header.map_or(((0, 0), 0), |((v, f), n)| ((*v, *f), n));
    let wide = flags & 1 == 1;
    let mut at = 8;
    (0..entries).map_while(move |_| {
        let item = if version == 0 {
            at += 2;
            u32::from(be16(ipma, at - 2)?)
        } else {
            at += 4;
            be32(ipma, at - 4)?
        };
        let count_at = at;
        let count = usize::from(*ipma.get(at)?);
        at += 1;
        let size = count * if wide { 2 } else { 1 };
        let bytes = ipma.get(at..at + size)?;
        at += size;
        let numbers = if wide {
            let pairs = bytes.as_chunks::<2>().0;
            pairs.iter().map(|n| u16::from_be_bytes(*n)).collect()
        } else {
            bytes.iter().map(|n| u16::from(*n)).collect()
        };
        Some(Association {
            item,
            count_at,
            numbers,
            end: at,
        })
    })
}

/// The number of a property as `ipma` writes it, without the bit before it.
pub(super) fn property_number(written: u16, ipma: &[u8]) -> usize {
    let wide = ipma.get(3).is_some_and(|f| f & 1 == 1);
    usize::from(written & if wide { 0x7FFF } else { 0x7F })
}

/// The numbers of the properties `ipma` gives the item `id`.
fn numbers_of(ipma: &[u8], id: u32) -> Option<Vec<usize>> {
    let entry = associations(ipma).find(|e| e.item == id)?;
    let numbers = entry.numbers.iter();
    Some(numbers.map(|n| property_number(*n, ipma)).collect())
}

/// The EXIF orientation of a picture turned to the left `left_turns` times and then mirrored: `Some(0)`
/// top and bottom change places, `Some(1)` left and right.
pub(super) const fn orientation(left_turns: u8, mirror: Option<u8>) -> u8 {
    match (left_turns, mirror) {
        (0, None) => 1,
        (1, None) => 8,
        (2, None) => 3,
        (_, None) => 6,
        (0, Some(0)) | (2, Some(1)) => 4,
        (0, Some(_)) | (2, Some(_)) => 2,
        (1, Some(0)) | (3, Some(1)) => 5,
        (_, Some(_)) => 7,
    }
}

#[cfg(test)]
mod tests;
