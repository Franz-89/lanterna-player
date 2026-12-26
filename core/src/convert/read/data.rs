//! The data tracks of an MP4 or MOV file, which mpv does not list: telemetry, timecodes and what a
//! camera writes of its own.

use std::io::{Read, Seek};

use crate::common::binary::bmff::{MAX_STEPS, Walk, children, find_moov, track_entry};

/// The handlers of pictures, sound, subtitles, chapter titles and hints for streaming: no data.
const NOT_DATA: [&[u8; 4]; 8] = [
    b"vide", b"soun", b"sbtl", b"subt", b"subp", b"text", b"clcp", b"hint",
];

/// What the data tracks of a file are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataTracks {
    /// The stream numbers of the telemetry of GoPro cameras, which MP4 and MOV take as it is.
    pub telemetry: Vec<i64>,
    /// Tracks of other kinds, which no new file takes. Timecodes are not among them: they are
    /// kept as a tag of the video.
    pub others: usize,
}

/// The data tracks of the MP4 or MOV file in `r` of `len` bytes. `ffmpeg` numbers its streams as
/// the tracks come.
pub(super) fn tracks<R: Read + Seek>(r: &mut R, len: u64) -> DataTracks {
    let mut steps = 0;
    let mut found = DataTracks::default();
    let Some(moov) = find_moov(r, len, &mut steps) else {
        return found;
    };
    let boxes = children(r, moov.content(), moov.end(), len, &mut steps, MAX_STEPS);
    let traks = boxes.iter().filter(|b| &b.kind == b"trak");
    for (stream, trak) in (0..).zip(traks) {
        let Some(track) = track_entry(r, trak, len, &mut steps, Walk::Lenient) else {
            continue;
        };
        if track.handler.is_some_and(|h| NOT_DATA.contains(&&h)) {
            continue;
        }
        match track.entry.map(|entry| entry.kind) {
            Some(kind) if &kind == b"gpmd" => found.telemetry.push(stream),
            Some(kind) if &kind == b"tmcd" => {}
            _ => found.others += 1,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(body.len() + 8).unwrap();
        [&size.to_be_bytes()[..], kind, body].concat()
    }

    /// A track of `handler` whose one sample entry is of `kind`.
    fn trak(handler: &[u8; 4], kind: &[u8; 4]) -> Vec<u8> {
        let hdlr = boxed(b"hdlr", &[&[0; 8][..], handler, &[0; 13]].concat());
        let entry = boxed(kind, &[0; 8]);
        let stsd = boxed(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat());
        let minf = boxed(b"minf", &boxed(b"stbl", &stsd));
        boxed(b"trak", &boxed(b"mdia", &[hdlr, minf].concat()))
    }

    fn of(traks: &[Vec<u8>]) -> DataTracks {
        let file = [
            boxed(b"ftyp", b"qt  \0\0\0\0"),
            boxed(b"moov", &traks.concat()),
        ]
        .concat();
        let len = file.len() as u64;
        tracks(&mut Cursor::new(file), len)
    }

    #[test]
    fn telemetry_is_told_by_its_stream_and_other_data_counted() {
        let found = of(&[
            trak(b"vide", b"avc1"),
            trak(b"soun", b"mp4a"),
            trak(b"meta", b"gpmd"),
            trak(b"tmcd", b"tmcd"),
            trak(b"meta", b"fdsc"),
            trak(b"camm", b"camm"),
        ]);
        assert_eq!(found.telemetry, [2]);
        assert_eq!(found.others, 2);
    }

    #[test]
    fn subtitles_chapters_and_hints_are_no_data() {
        let found = of(&[
            trak(b"subp", b"mp4s"),
            trak(b"sbtl", b"tx3g"),
            trak(b"text", b"text"),
            trak(b"clcp", b"c608"),
            trak(b"hint", b"rtp "),
        ]);
        assert_eq!(found, DataTracks::default());
        assert_eq!(of(&[]), DataTracks::default());
    }
}
