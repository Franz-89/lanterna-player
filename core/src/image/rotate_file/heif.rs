//! The turn of a HEIC: the `irot` property of the main picture and of what goes with it (thumbnail,
//! gain map and other auxiliary pictures, and the tone-mapped picture made of it with its map), each
//! turned by the same quarter turns from its own value. The mirror (`imir`) stays. The EXIF
//! Orientation, which only informs, follows when it said what the picture did.
//!
//! A property that is there changes in one byte. A main picture without `irot` (and a map without
//! one beside an upright picture) gets a copy of the file with one property more: the boxes around
//! it grow, and every position `iloc` gives past `meta` moves with its data.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Cursor, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use super::ifd::Ifd0;
use super::{Patch, Plan, Rewrite, SaveError, compose, read_whole};
use crate::common::binary::bmff::{BoxHdr, all_children};
use crate::common::binary::bytes::{be16, be32};
use crate::image::heif::items::{Item, Location, Locations, iinf_count, parse_iinf, parse_iloc};
use crate::image::heif::{self as container, Association};

/// Boxes in one list.
const MAX_BOXES: usize = 4096;

pub(super) fn orientation(file: &mut BufReader<File>) -> u8 {
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return 0;
    };
    container::main_picture(file, len).map_or(0, |m| m.orientation)
}

pub(super) fn plan(real: &Path, len: u64, new: u8) -> Result<Plan, SaveError> {
    let data = read_whole(real, len)?;
    let tree = Tree::read(&data)?;
    let change = change(&tree, new)?;
    let Some(change) = change else {
        return Ok(Plan::Nothing);
    };
    if change.added.is_empty() {
        let mut patches = change.turns;
        patches.extend(change.exif);
        return Ok(Plan::InPlace(patches));
    }
    let copy = copy(&tree, &change)?;
    Ok(Plan::Rewrite(Rewrite {
        check: Box::new(move |data, written| check(data, written, &change, new)),
        data,
        prefix: copy.prefix,
        tail_from: copy.tail_from,
        patches: copy.patches,
    }))
}

fn refused<T>(why: &'static str) -> Result<T, SaveError> {
    Err(SaveError::Refused(why))
}

const BAD: SaveError = SaveError::Refused("the boxes do not parse");

/// The boxes that fill `parent`, all of them, after `skip` bytes of its own content.
fn boxes(data: &[u8], parent: BoxHdr, skip: u64) -> Result<Vec<BoxHdr>, SaveError> {
    let parent = BoxHdr {
        hdr: parent.hdr + skip,
        ..parent
    };
    if parent.hdr > parent.size && parent.size > 0 {
        return Err(BAD);
    }
    let mut steps = 0;
    let len = data.len() as u64;
    all_children(&mut Cursor::new(data), &parent, len, &mut steps, MAX_BOXES).ok_or(BAD)
}

fn only(list: &[BoxHdr], kind: &[u8; 4]) -> Result<Option<BoxHdr>, SaveError> {
    let mut found = list.iter().filter(|b| &b.kind == kind);
    let first = found.next().copied();
    if found.next().is_some() {
        return refused("a box that should be one is there twice");
    }
    Ok(first)
}

fn needed(list: &[BoxHdr], kind: &[u8; 4]) -> Result<BoxHdr, SaveError> {
    only(list, kind)?.ok_or(BAD)
}

fn span(b: BoxHdr) -> Range<usize> {
    b.pos as usize..b.end() as usize
}

fn content(data: &[u8], b: BoxHdr) -> &[u8] {
    &data[b.content() as usize..b.end() as usize]
}

fn unique(ids: impl Iterator<Item = u32>) -> bool {
    let mut seen = HashSet::new();
    ids.into_iter().all(|id| seen.insert(id))
}

struct Reference {
    kind: [u8; 4],
    from: u32,
    to: Vec<u32>,
}

/// What the file says of its items, all of it read: anything that does not parse refuses the file.
struct Tree<'a> {
    data: &'a [u8],
    top: Vec<BoxHdr>,
    meta: BoxHdr,
    /// The boxes of `meta`.
    parts: Vec<BoxHdr>,
    primary: u32,
    items: Vec<Item>,
    iloc: BoxHdr,
    locations: Locations,
    iprp: BoxHdr,
    ipco: BoxHdr,
    ipma: BoxHdr,
    /// The boxes of `ipco`; a property number is its place from 1.
    properties: Vec<BoxHdr>,
    associations: Vec<Association>,
    references: Vec<Reference>,
}

/// The turn and the mirror of an item: the `irot` property (its place from 0) and its value, and the
/// axis of `imir`.
#[derive(Debug, Clone, Copy)]
struct Turning {
    irot: Option<(usize, u8)>,
    imir: Option<u8>,
}

impl Turning {
    /// As an EXIF orientation.
    fn orientation(self) -> u8 {
        let turns = self.irot.map_or(0, |(_, value)| value & 3);
        container::orientation(turns, self.imir.map(|axis| axis & 1))
    }

    /// The quarter turns to the left that, with this mirror, show the item as `orientation`.
    fn left_turns_for(self, orientation: u8) -> Result<u8, SaveError> {
        (0..4)
            .find(|k| container::orientation(*k, self.imir.map(|axis| axis & 1)) == orientation)
            .ok_or(SaveError::Refused("no turn gives that orientation"))
    }
}

impl<'a> Tree<'a> {
    fn read(data: &'a [u8]) -> Result<Self, SaveError> {
        let root = BoxHdr {
            pos: 0,
            size: data.len() as u64,
            kind: *b"root",
            hdr: 0,
        };
        let top = boxes(data, root, 0)?;
        let meta = needed(&top, b"meta")?;
        // A full box: version and flags come first.
        let parts = boxes(data, meta, 4)?;
        let pitm = content(data, needed(&parts, b"pitm")?);
        let primary = match pitm.first() {
            Some(0) => be16(pitm, 4).map(u32::from),
            Some(_) => be32(pitm, 4),
            None => None,
        }
        .ok_or(BAD)?;

        let iinf = content(data, needed(&parts, b"iinf")?);
        let items = parse_iinf(iinf);
        if iinf_count(iinf) != Some(items.len() as u32) || !unique(items.iter().map(|i| i.id)) {
            return refused("the list of items does not parse");
        }
        if !items.iter().any(|i| i.id == primary) {
            return refused("no main item");
        }
        let iloc = needed(&parts, b"iloc")?;
        let locations = parse_iloc(content(data, iloc));
        if !locations.complete
            || locations.version > 2
            || !unique(locations.locations.iter().map(|l| l.id))
        {
            return refused("the positions of the items do not parse");
        }

        let iprp = needed(&parts, b"iprp")?;
        let lists = boxes(data, iprp, 0)?;
        let (ipco, ipma) = (needed(&lists, b"ipco")?, needed(&lists, b"ipma")?);
        let properties = boxes(data, ipco, 0)?;
        if properties.last().map_or(ipco.content(), BoxHdr::end) != ipco.end() {
            return refused("the list of properties does not parse");
        }
        let numbers = content(data, ipma);
        let associations: Vec<Association> = container::associations(numbers).collect();
        let whole = be32(numbers, 4) == Some(associations.len() as u32)
            && associations.last().map_or(8, |a| a.end) == numbers.len()
            && unique(associations.iter().map(|a| a.item))
            && associations.iter().all(|a| {
                let mut all = a.numbers.iter();
                all.all(|n| container::property_number(*n, numbers) <= properties.len())
            });
        if !whole {
            return refused("the properties of the items do not parse");
        }

        let mut references = Vec::new();
        if let Some(iref) = only(&parts, b"iref")? {
            let wide = content(data, iref).first().is_some_and(|v| *v != 0);
            for entry in boxes(data, iref, 4)? {
                let (from, to, count) =
                    container::reference(content(data, entry), wide).ok_or(BAD)?;
                if to.len() != count {
                    return refused("a reference does not parse");
                }
                references.push(Reference {
                    kind: entry.kind,
                    from,
                    to,
                });
            }
        }

        if let Some(groups) = only(&parts, b"grpl")? {
            for group in boxes(data, groups, 0)? {
                if &group.kind != b"ster" {
                    continue;
                }
                let group = content(data, group);
                let count = be32(group, 8).ok_or(BAD)? as usize;
                let ids = group.get(12..).ok_or(BAD)?;
                let ids = ids.get(..count.checked_mul(4).ok_or(BAD)?).ok_or(BAD)?;
                if ids
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|id| u32::from_be_bytes(*id) == primary)
                {
                    return refused("one picture of a stereo pair");
                }
            }
        }

        Ok(Self {
            data,
            top,
            meta,
            parts,
            primary,
            items,
            iloc,
            locations,
            iprp,
            ipco,
            ipma,
            properties,
            associations,
            references,
        })
    }

    /// What `ipma` says of the item `id`.
    fn association(&self, id: u32) -> Option<&Association> {
        self.associations.iter().find(|a| a.item == id)
    }

    /// The places (from 0) of the properties of the item `id`, in its order.
    fn properties_of(&self, id: u32) -> impl Iterator<Item = usize> {
        let numbers = content(self.data, self.ipma);
        let written = self.association(id).map_or(&[][..], |a| &a.numbers);
        written
            .iter()
            .filter_map(|n| container::property_number(*n, numbers).checked_sub(1))
    }

    fn kind_of(&self, id: u32) -> Option<[u8; 4]> {
        self.items.iter().find(|i| i.id == id).map(|i| i.kind)
    }

    fn turning(&self, id: u32) -> Result<Turning, SaveError> {
        let mut turning = Turning {
            irot: None,
            imir: None,
        };
        for place in self.properties_of(id) {
            let property = self.properties[place];
            if !matches!(&property.kind, b"irot" | b"imir") {
                continue;
            }
            let value = *content(self.data, property).first().ok_or(BAD)?;
            if &property.kind == b"imir" {
                if turning.imir.replace(value).is_some() {
                    return refused("an item with two mirrors");
                }
            } else if turning.imir.is_some() {
                return refused("the mirror comes before the turn");
            } else if turning.irot.replace((place, value)).is_some() {
                return refused("an item with two turns");
            }
        }
        Ok(turning)
    }

    /// The items `kind` refers to from `from`.
    fn referred(&self, kind: &[u8; 4], from: u32) -> impl Iterator<Item = u32> {
        self.references
            .iter()
            .filter(move |r| &r.kind == kind && r.from == from)
            .flat_map(|r| r.to.iter().copied())
    }

    /// The items that refer to the main one by `kind`.
    fn referring(&self, kind: &[u8; 4]) -> impl Iterator<Item = u32> {
        self.references
            .iter()
            .filter(move |r| &r.kind == kind && r.to.contains(&self.primary))
            .map(|r| r.from)
            .filter(|from| *from != self.primary)
    }
}

/// What a save changes.
struct Change {
    /// The bytes of the `irot` properties that are there.
    turns: Vec<Patch>,
    /// The items that get a property they do not have, and its value.
    added: Vec<u32>,
    value: u8,
    /// The bytes of the EXIF orientation.
    exif: Vec<Patch>,
}

/// `None` when the file says `new` already.
fn change(tree: &Tree, new: u8) -> Result<Option<Change>, SaveError> {
    let primary = tree.primary;
    let old = tree.turning(primary)?.orientation();
    let shown = container::main_picture(&mut Cursor::new(tree.data), tree.data.len() as u64);
    if shown.map(|m| m.orientation) != Some(old) {
        return refused("the main picture cannot be read");
    }
    let turns = (0..4)
        .find(|t| compose(old, *t) == new)
        .ok_or(SaveError::Refused("not a turn of the picture"))?;
    if turns == 0 {
        return Ok(None);
    }

    let mut auxiliary: Vec<u32> = tree.referring(b"auxl").collect();
    // A tone-mapped picture is shown in place of the main one, by its own turn. Any other picture
    // derived from the main one is made of it already turned.
    let mut tone_mapped = Vec::new();
    for item in tree.referring(b"dimg") {
        if tree.kind_of(item).as_ref() != Some(b"tmap") {
            continue;
        }
        if tree.turning(item)?.irot.is_none() {
            return refused("a tone-mapped picture without a turn");
        }
        auxiliary.extend(tree.referred(b"dimg", item).filter(|map| *map != primary));
        tone_mapped.push(item);
    }
    let mut with_it = auxiliary.clone();
    with_it.extend(tree.referring(b"thmb"));
    let mut set = vec![primary];
    set.extend(&with_it);
    set.extend(tone_mapped);
    set.sort_unstable();
    set.dedup();

    // A picture joined from others is turned as a whole: a turn of a piece would come on top.
    for item in &set {
        let joined = matches!(tree.kind_of(*item).as_ref(), Some(b"grid" | b"iovl"));
        if joined || *item == primary {
            for piece in tree.referred(b"dimg", *item) {
                if tree.turning(piece)?.irot.is_some() {
                    return refused("a piece of the picture has a turn of its own");
                }
            }
        }
    }

    let mut adds = tree.turning(primary)?.irot.is_none();
    if old == 1 {
        for item in &auxiliary {
            adds |= tree.turning(*item)?.irot.is_none();
        }
    }
    let mut changed: BTreeMap<usize, u8> = BTreeMap::new();
    let mut added = Vec::new();
    let mut value = None;
    for item in &set {
        let turning = tree.turning(*item)?;
        if turning.irot.is_none() && !(adds && (*item == primary || with_it.contains(item))) {
            continue;
        }
        let left = turning.left_turns_for(compose(turning.orientation(), turns))?;
        match turning.irot {
            Some((place, was)) => {
                let byte = was & !3 | left;
                if changed.insert(place, byte).is_some_and(|b| b != byte) {
                    return refused("one turn is shared by pictures that need two");
                }
            }
            None => {
                added.push(*item);
                if value.replace(left).is_some_and(|v| v != left) {
                    return refused("the new turns would differ");
                }
            }
        }
    }
    for place in changed.keys() {
        let mut users = tree.associations.iter().map(|a| a.item);
        if users.any(|item| !set.contains(&item) && tree.properties_of(item).any(|p| p == *place)) {
            return refused("a turn is shared with another picture");
        }
    }
    let turns = changed
        .into_iter()
        .map(|(place, byte)| {
            let at = tree.properties[place].content();
            Patch {
                at,
                old: vec![tree.data[at as usize]],
                new: vec![byte],
            }
        })
        .collect();
    Ok(Some(Change {
        turns,
        added,
        value: value.unwrap_or(0),
        exif: exif_patches(tree, old, new),
    }))
}

/// The EXIF Orientation of the main picture, where it says `old`. A block that is not as expected
/// is left as it is.
fn exif_patches(tree: &Tree, old: u8, new: u8) -> Vec<Patch> {
    let mut patches: Vec<Patch> = tree
        .referring(b"cdsc")
        .filter(|item| tree.kind_of(*item).as_ref() == Some(b"Exif"))
        .filter_map(|item| {
            let location = tree.locations.locations.iter().find(|l| l.id == item)?;
            let [extent] = &location.extents[..] else {
                return None;
            };
            if location.method != 0 || location.data_reference != 0 {
                return None;
            }
            let start = usize::try_from(location.base.checked_add(extent.offset)?).ok()?;
            let block = tree.data.get(start..)?;
            let block = match usize::try_from(extent.length).ok()? {
                0 => block,
                length => block.get(..length)?,
            };
            // How far into the item the TIFF starts comes first.
            let tiff_at = usize::try_from(be32(block, 0)?).ok()?.checked_add(4)?;
            let tiff = block.get(tiff_at..)?;
            let ifd = Ifd0::read(tiff).ok()?;
            let entry = ifd.orientation?;
            if !ifd.is_one_short(tiff, entry) || ifd.order.u16(tiff, entry + 8) != Some(old.into())
            {
                return None;
            }
            let at = start + tiff_at + entry + 8;
            Some(Patch {
                at: at as u64,
                old: tree.data[at..at + 2].to_vec(),
                new: ifd.order.u16_bytes(new.into()).to_vec(),
            })
        })
        .collect();
    patches.sort_by_key(|p| p.at);
    patches.dedup_by_key(|p| p.at);
    patches
}

/// The parts of the copy.
struct Copy {
    prefix: Vec<u8>,
    tail_from: usize,
    patches: Vec<Patch>,
}

/// Bytes that take the place of a range of the original.
type Edit = (Range<usize>, Vec<u8>);

/// The box of a new `irot`.
fn irot(value: u8) -> [u8; 9] {
    [0, 0, 0, 9, b'i', b'r', b'o', b't', value]
}

/// The file with one property more: everything up to the end of `meta` made anew.
fn copy(tree: &Tree, change: &Change) -> Result<Copy, SaveError> {
    let data = tree.data;
    if tree.top.iter().any(|b| &b.kind == b"moov") {
        return refused("a movie, whose positions would move");
    }
    for b in [tree.meta, tree.iprp, tree.ipco, tree.ipma] {
        if b.hdr != 8 || be32(data, b.pos as usize) == Some(0) {
            return refused("a box whose size cannot grow");
        }
    }
    let numbers = content(data, tree.ipma);
    let wide = numbers.get(3).is_some_and(|f| f & 1 == 1);
    let width = if wide { 2 } else { 1 };
    let number = tree.properties.len() + 1;
    if number > if wide { 0x7FFF } else { 0x7F } {
        return refused("no number left for a property");
    }
    // The bit before the number: the property must be understood.
    let written = if wide {
        (number as u16 | 0x8000).to_be_bytes().to_vec()
    } else {
        vec![number as u8 | 0x80]
    };
    let property = irot(change.value);
    let more = change.added.len() * width;
    let added = property.len() + more;

    let mut edits: Vec<Edit> = Vec::new();
    for (b, grows) in [
        (tree.meta, added),
        (tree.iprp, added),
        (tree.ipco, property.len()),
        (tree.ipma, more),
    ] {
        let size = u32::try_from(b.size + grows as u64)
            .map_err(|_| SaveError::Refused("a box is too big"))?;
        let at = b.pos as usize;
        edits.push((at..at + 4, size.to_be_bytes().to_vec()));
    }
    let end = tree.ipco.end() as usize;
    edits.push((end..end, property.to_vec()));
    for item in &change.added {
        let entry = tree
            .association(*item)
            .ok_or(SaveError::Refused("a picture without properties"))?;
        let count = u8::try_from(entry.numbers.len() + 1)
            .map_err(|_| SaveError::Refused("a picture with too many properties"))?;
        // Before the mirror, which comes after the turn.
        let index = tree
            .properties_of_entry(entry)
            .position(|kind| &kind == b"imir")
            .unwrap_or(entry.numbers.len());
        let count_at = tree.ipma.content() as usize + entry.count_at;
        let at = count_at + 1 + index * width;
        edits.push((count_at..count_at + 1, vec![count]));
        edits.push((at..at, written.clone()));
    }
    for patch in &change.turns {
        let at = patch.at as usize;
        edits.push((at..at + patch.new.len(), patch.new.clone()));
    }
    move_positions(tree, added as u64, &mut edits)?;

    let tail_from = tree.meta.end() as usize;
    let mut patches = Vec::new();
    for patch in &change.exif {
        let at = patch.at as usize;
        if at >= tail_from {
            patches.push(patch.clone());
        } else {
            edits.push((at..at + patch.new.len(), patch.new.clone()));
        }
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut prefix = Vec::with_capacity(tail_from + added);
    let mut from = 0;
    for (range, bytes) in edits {
        if range.start < from || range.end > tail_from {
            return refused("the changes would overlap");
        }
        prefix.extend_from_slice(&data[from..range.start]);
        prefix.extend_from_slice(&bytes);
        from = range.end;
    }
    prefix.extend_from_slice(&data[from..tail_from]);
    Ok(Copy {
        prefix,
        tail_from,
        patches,
    })
}

impl Tree<'_> {
    /// The kinds of the properties of `entry`, one for each number.
    fn properties_of_entry(&self, entry: &Association) -> impl Iterator<Item = [u8; 4]> {
        let numbers = content(self.data, self.ipma);
        entry.numbers.iter().map(move |n| {
            let place = container::property_number(*n, numbers).checked_sub(1);
            place.map_or(*b"none", |p| self.properties[p].kind)
        })
    }
}

/// Every position in the file that lies after `meta` grows by `added`.
fn move_positions(tree: &Tree, added: u64, edits: &mut Vec<Edit>) -> Result<(), SaveError> {
    let (start_of_meta, end_of_meta) = (tree.meta.pos, tree.meta.end());
    let len = tree.data.len() as u64;
    let iloc = tree.iloc.content() as usize;
    let mut field = |at: usize, size: usize, value: u64| {
        if size < 8 && value >> (8 * size) != 0 {
            return refused("a position does not fit");
        }
        let at = iloc + at;
        edits.push((at..at + size, value.to_be_bytes()[8 - size..].to_vec()));
        Ok(())
    };
    for location in &tree.locations.locations {
        if location.data_reference != 0 {
            return refused("data in another file");
        }
        match location.method {
            0 => {}
            // In `idat`, or in other items.
            1 | 2 => continue,
            _ => return refused("an unknown kind of position"),
        }
        let mut base_moves = false;
        for extent in &location.extents {
            let start = location
                .base
                .checked_add(extent.offset)
                .ok_or(SaveError::Refused("a position out of the file"))?;
            let end = match extent.length {
                0 => Some(len),
                length => start.checked_add(length),
            };
            let Some(end) = end.filter(|end| *end <= len && start <= len) else {
                return refused("a position out of the file");
            };
            if start < end_of_meta && end > start_of_meta {
                return refused("data inside the boxes");
            }
            if start < end_of_meta {
                continue;
            }
            if location.offset_size > 0 {
                let moved = extent.offset + added;
                field(extent.offset_at, location.offset_size, moved)?;
            } else if location.base_size > 0 {
                base_moves = true;
            } else {
                return refused("a position that cannot move");
            }
        }
        if base_moves {
            field(location.base_at, location.base_size, location.base + added)?;
        }
    }
    Ok(())
}

/// The data of the item at `location`, in the file `tree` was read from.
fn data_of(tree: &Tree, location: &Location) -> Option<Vec<u8>> {
    let idat = only(&tree.parts, b"idat").ok()?;
    let from = match location.method {
        0 => tree.data,
        1 => content(tree.data, idat?),
        // Parts of other items, which are compared by their own.
        _ => return Some(Vec::new()),
    };
    let mut data = Vec::new();
    for extent in &location.extents {
        let start = usize::try_from(location.base.checked_add(extent.offset)?).ok()?;
        let piece = from.get(start..)?;
        data.extend_from_slice(match extent.length {
            0 => piece,
            length => piece.get(..usize::try_from(length).ok()?)?,
        });
    }
    Some(data)
}

/// The copy says the orientation `new`, and every item of it has the data and the properties it had,
/// but for the planned turns.
fn check(data: &[u8], written: &[u8], change: &Change, new: u8) -> Result<(), SaveError> {
    let wrong = |why| Err(SaveError::bad_copy(why));
    // The original with the bytes that change where it stands.
    let mut expected = data.to_vec();
    for patch in change.turns.iter().chain(&change.exif) {
        let at = patch.at as usize;
        expected[at..at + patch.new.len()].copy_from_slice(&patch.new);
    }
    let (old, made) = (Tree::read(&expected)?, Tree::read(written)?);
    let shown = container::main_picture(&mut Cursor::new(written), written.len() as u64);
    if shown.map(|m| m.orientation) != Some(new) || made.primary != old.primary {
        return wrong("the copy does not say the orientation");
    }

    let same_boxes = |a: &[BoxHdr], b: &[BoxHdr], changed: &[&[u8; 4]]| {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                a.kind == b.kind
                    && (changed.contains(&&a.kind) || expected[span(*a)] == written[span(*b)])
            })
    };
    if !same_boxes(&old.top, &made.top, &[b"meta"])
        || !same_boxes(&old.parts, &made.parts, &[b"iloc", b"iprp"])
    {
        return wrong("the copy changes a box that stays");
    }
    let count = old.properties.len();
    let new_property = made.properties.get(count).map(|p| &written[span(*p)]);
    if made.properties.len() != count + 1
        || !same_boxes(&old.properties, &made.properties[..count], &[])
        || new_property != Some(&irot(change.value)[..])
    {
        return wrong("the copy has other properties");
    }
    for item in &old.items {
        let mut places: Vec<usize> = old.properties_of(item.id).collect();
        if change.added.contains(&item.id) {
            let index = places
                .iter()
                .position(|p| &old.properties[*p].kind == b"imir")
                .unwrap_or(places.len());
            places.insert(index, count);
        }
        if !made.properties_of(item.id).eq(places) || made.kind_of(item.id) != Some(item.kind) {
            return wrong("an item of the copy has other properties");
        }
    }
    let (was, is) = (&old.locations.locations, &made.locations.locations);
    let same_data = was.len() == is.len()
        && was.iter().zip(is).all(|(a, b)| {
            a.id == b.id
                && a.method == b.method
                && data_of(&old, a).is_some_and(|d| data_of(&made, b) == Some(d))
        });
    if made.items.len() != old.items.len() || !same_data {
        return wrong("an item of the copy has other data");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
