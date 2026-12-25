//! The fonts attached to a Matroska file: mpv lists attachments only when they are pictures.

use std::io::{Read, Seek};

use crate::common::binary::bmff::MAX_STEPS;
use crate::common::binary::ebml::*;
use crate::common::binary::read_at;

const ID_ATTACHMENTS: u32 = 0x1941_A469;
const ID_ATTACHED_FILE: u32 = 0x61A7;
const ID_FILE_MIME_TYPE: u32 = 0x4660;
const ID_FILE_NAME: u32 = 0x466E;
/// Longest `SeekHead`, MIME type and name that are read.
const MAX_SEEK_HEAD: u64 = 16 * 1024;
const MAX_TEXT: u64 = 1024;

/// How many fonts are attached to the Matroska file in `r`, of `len` bytes; 0 when it is not one
/// or cannot be read. Only headers are read, not the files.
pub(super) fn attachments<R: Read + Seek>(r: &mut R, len: u64) -> usize {
    find(r, len).map_or(0, |(start, end)| count(r, start, end))
}

/// Where the body of the `Attachments` element starts and ends.
fn find<R: Read + Seek>(r: &mut R, len: u64) -> Option<(u64, u64)> {
    let (data, end, _) = find_segment(r, len)?;
    let mut pos = data;
    let mut sought: Option<u64> = None;
    for _ in 0..MAX_STEPS {
        let e = ebml_at(r, pos, end)?;
        if e.id == ID_CLUSTER {
            // Attachments normally come before the clusters; when they do not, the SeekHead may say
            // where.
            let at = sought.filter(|at| (data..end).contains(at))?;
            let found = ebml_at(r, at, end).filter(|e| e.id == ID_ATTACHMENTS)?;
            let start = at.checked_add(found.hdr)?;
            return Some((start, start.checked_add(found.size?)?.min(end)));
        }
        let size = e.size?;
        let start = pos.checked_add(e.hdr)?;
        match e.id {
            ID_ATTACHMENTS => return Some((start, start.checked_add(size)?.min(end))),
            ID_SEEKHEAD if size <= MAX_SEEK_HEAD && sought.is_none() => {
                sought = read_at(r, start, size, len)
                    .and_then(|body| {
                        seek_head_entries(&body)
                            .into_iter()
                            .find_map(|(id, at)| (id == ID_ATTACHMENTS).then_some(at))
                    })
                    .and_then(|at| data.checked_add(at));
            }
            _ => {}
        }
        pos = start.checked_add(size)?;
    }
    None
}

fn count<R: Read + Seek>(r: &mut R, start: u64, end: u64) -> usize {
    let mut found = 0;
    let mut pos = start;
    for _ in 0..MAX_STEPS {
        let Some(file) = ebml_at(r, pos, end) else {
            break;
        };
        let Some(next) = file
            .size
            .and_then(|size| pos.checked_add(file.hdr)?.checked_add(size))
            .filter(|&next| next <= end)
        else {
            break;
        };
        if file.id == ID_ATTACHED_FILE && is_font(r, pos + file.hdr, next) {
            found += 1;
        }
        pos = next;
    }
    found
}

/// Whether the attached file between `pos` and `end` says by its type or its name that it is a font.
fn is_font<R: Read + Seek>(r: &mut R, mut pos: u64, end: u64) -> bool {
    for _ in 0..16 {
        let Some(e) = ebml_at(r, pos, end) else {
            break;
        };
        let (Some(size), Some(start)) = (e.size, pos.checked_add(e.hdr)) else {
            break;
        };
        if matches!(e.id, ID_FILE_MIME_TYPE | ID_FILE_NAME) && size <= MAX_TEXT {
            let font = read_at(r, start, size, end).is_some_and(|text| {
                let text = String::from_utf8_lossy(&text).to_ascii_lowercase();
                let text = text.trim_end_matches('\0');
                match e.id {
                    ID_FILE_MIME_TYPE => ["font", "truetype", "opentype"]
                        .iter()
                        .any(|kind| text.contains(kind)),
                    _ => [".ttf", ".otf", ".ttc"]
                        .iter()
                        .any(|end| text.ends_with(end)),
                }
            });
            if font {
                return true;
            }
        }
        let Some(next) = start.checked_add(size) else {
            break;
        };
        pos = next;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// An element with a size of one byte, or of two.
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

    fn attached(mime: &str) -> Vec<u8> {
        named("file", mime)
    }

    fn named(name: &str, mime: &str) -> Vec<u8> {
        let mut body = element(ID_FILE_NAME, name.as_bytes());
        body.extend(element(ID_FILE_MIME_TYPE, mime.as_bytes()));
        body.extend(element(0x465C, &[0; 40]));
        element(ID_ATTACHED_FILE, &body)
    }

    fn file(segment: &[u8]) -> Vec<u8> {
        let mut out = element(ID_EBML, &[]);
        out.extend(element(ID_SEGMENT, segment));
        out
    }

    fn counted(bytes: Vec<u8>) -> usize {
        let len = bytes.len() as u64;
        attachments(&mut Cursor::new(bytes), len)
    }

    fn three() -> Vec<u8> {
        let files = [
            attached("font/ttf"),
            attached("image/jpeg"),
            attached("application/x-truetype-font"),
            attached("text/plain"),
        ]
        .concat();
        element(ID_ATTACHMENTS, &files)
    }

    #[test]
    fn attached_fonts_are_counted() {
        let mut segment = three();
        segment.extend(element(ID_CLUSTER, &[0; 8]));
        assert_eq!(counted(file(&segment)), 2);
        assert_eq!(counted(file(&element(ID_CLUSTER, &[0; 8]))), 0);
        assert_eq!(counted(b"not a Matroska file at all".to_vec()), 0);
        let by_name = named("Sign.OTF", "application/octet-stream");
        assert_eq!(counted(file(&element(ID_ATTACHMENTS, &by_name))), 1);
    }

    #[test]
    fn attachments_after_the_clusters_are_found_by_the_seek_head() {
        let cluster = element(ID_CLUSTER, &[0; 8]);
        let head = |at: u64| {
            let mut seek = element(ID_SEEK_ID, &ID_ATTACHMENTS.to_be_bytes());
            seek.extend(element(ID_SEEK_POS, &at.to_be_bytes()));
            element(ID_SEEKHEAD, &element(ID_SEEK, &seek))
        };
        let at = (head(0).len() + cluster.len()) as u64;
        let segment = [head(at), cluster, three()].concat();
        assert_eq!(counted(file(&segment)), 2);
    }
}
