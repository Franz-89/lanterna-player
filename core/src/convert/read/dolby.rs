//! What the colours under Dolby Vision are, which the file says in its Dolby Vision record and mpv
//! does not tell: MP4 keeps the record in the sample entry of the video, Matroska beside its track.

use std::io::{Read, Seek};

use crate::common::binary::bmff::{
    MAX_STEPS, VISUAL_ENTRY_FIELDS, Walk, children, find_moov, track_entry,
};
use crate::common::binary::ebml::*;
use crate::common::binary::read_at;

const ID_BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
const ID_BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
const ID_BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;
/// Largest `Tracks` element that is read.
const MAX_TRACKS: u64 = 1024 * 1024;
const RECORDS: [&[u8; 4]; 2] = [b"dvcC", b"dvvC"];

/// The compatibility of the base layer (0 none, 1 and 6 HDR10, 2 normal colours, 4 HLG) of the
/// first video with a record, in the MP4 or Matroska file in `r` of `len` bytes.
pub(super) fn compatibility<R: Read + Seek>(r: &mut R, len: u64) -> Option<u8> {
    if read_at(r, 0, 4, len)? == ID_EBML.to_be_bytes() {
        matroska(r, len)
    } else {
        mp4(r, len)
    }
}

/// The field of a `DOVIDecoderConfigurationRecord`: the high half of its fifth byte.
fn of_record(record: &[u8]) -> Option<u8> {
    record.get(4).map(|byte| byte >> 4)
}

fn mp4<R: Read + Seek>(r: &mut R, len: u64) -> Option<u8> {
    let mut steps = 0;
    let moov = find_moov(r, len, &mut steps)?;
    for trak in children(r, moov.content(), moov.end(), len, &mut steps, 64) {
        if &trak.kind != b"trak" {
            continue;
        }
        let Some(track) = track_entry(r, &trak, len, &mut steps, Walk::Lenient) else {
            continue;
        };
        let Some(entry) = track.entry.filter(|_| track.handler == Some(*b"vide")) else {
            continue;
        };
        let first = entry.content() + VISUAL_ENTRY_FIELDS;
        for found in children(r, first, entry.end(), len, &mut steps, 32) {
            if RECORDS.contains(&&found.kind) && found.size - found.hdr >= 5 {
                return of_record(&read_at(r, found.content(), 5, len)?);
            }
        }
    }
    None
}

fn matroska<R: Read + Seek>(r: &mut R, len: u64) -> Option<u8> {
    let (data, end, _) = find_segment(r, len)?;
    let mut pos = data;
    for _ in 0..MAX_STEPS {
        let e = ebml_at(r, pos, end)?;
        let size = e.size?;
        let start = pos.checked_add(e.hdr)?;
        match e.id {
            ID_TRACKS if size <= MAX_TRACKS => {
                return of_tracks(&read_at(r, start, size, len)?);
            }
            // The tracks of the files that carry Dolby Vision come before the pictures.
            ID_CLUSTER => return None,
            _ => pos = start.checked_add(size)?,
        }
    }
    None
}

/// Body of a `Tracks` element.
fn of_tracks(body: &[u8]) -> Option<u8> {
    let entries = ebml_elements(body).into_iter();
    let mappings = entries
        .filter(|(id, _)| *id == ID_TRACK_ENTRY)
        .flat_map(|(_, entry)| ebml_elements(entry))
        .filter(|(id, _)| *id == ID_BLOCK_ADDITION_MAPPING);
    for (_, mapping) in mappings {
        let fields = ebml_elements(mapping);
        let field = |wanted| fields.iter().find(|(id, _)| *id == wanted).map(|f| f.1);
        let record = field(ID_BLOCK_ADD_ID_TYPE).map(uint).is_some_and(|kind| {
            RECORDS
                .iter()
                .any(|&r| u64::from(u32::from_be_bytes(*r)) == kind)
        });
        if record {
            return field(ID_BLOCK_ADD_ID_EXTRA_DATA).and_then(of_record);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// A record of profile 8 over the base `compatibility`.
    fn record(compatibility: u8) -> [u8; 8] {
        [1, 0, 8 << 1, 0b0010_1101, compatibility << 4, 0, 0, 0]
    }

    fn of(bytes: Vec<u8>) -> Option<u8> {
        let len = bytes.len() as u64;
        compatibility(&mut Cursor::new(bytes), len)
    }

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (8 + body.len() as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(body);
        out
    }

    fn movie(extensions: &[u8]) -> Vec<u8> {
        let mut entry = vec![0; VISUAL_ENTRY_FIELDS as usize];
        entry.extend(extensions);
        let mut list = vec![0, 0, 0, 0, 0, 0, 0, 1];
        list.extend(boxed(b"hvc1", &entry));
        let stbl = boxed(b"stbl", &boxed(b"stsd", &list));
        let mut handler = vec![0; 8];
        handler.extend(b"vide");
        handler.extend([0; 13]);
        let mdia = [boxed(b"hdlr", &handler), boxed(b"minf", &stbl)].concat();
        let trak = boxed(b"trak", &boxed(b"mdia", &mdia));
        [boxed(b"ftyp", b"isom0000"), boxed(b"moov", &trak)].concat()
    }

    #[test]
    fn the_base_is_read_from_the_sample_entry_of_mp4() {
        let hvcc = boxed(b"hvcC", &[0; 23]);
        for kind in RECORDS {
            let entry = [hvcc.clone(), boxed(kind, &record(2))].concat();
            assert_eq!(of(movie(&entry)), Some(2));
        }
        assert_eq!(of(movie(&hvcc)), None);
        assert_eq!(of(b"nothing".to_vec()), None);
    }

    fn element(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id
            .to_be_bytes()
            .into_iter()
            .skip_while(|&b| b == 0)
            .collect();
        out.extend((0x4000 | body.len() as u16).to_be_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn the_base_is_read_from_the_track_of_matroska() {
        let mapping = [
            element(ID_BLOCK_ADD_ID_TYPE, b"dvvC"),
            element(ID_BLOCK_ADD_ID_EXTRA_DATA, &record(4)),
        ]
        .concat();
        let track = element(
            ID_TRACK_ENTRY,
            &element(ID_BLOCK_ADDITION_MAPPING, &mapping),
        );
        let mut file = element(ID_EBML, &[]);
        file.extend(element(ID_SEGMENT, &element(ID_TRACKS, &track)));
        assert_eq!(of(file), Some(4));
    }
}
