//! The data tracks of an MP4 or MOV file, which mpv does not list: telemetry, timecodes and what a
//! camera writes of its own.

use std::io::{Read, Seek};

use crate::common::binary::bmff::{MAX_STEPS, Walk, children, find_moov, track_entry};

/// The handlers of pictures, sound, subtitles, chapter titles and hints for streaming: no data.
const NOT_DATA: [&[u8; 4]; 7] = [
    b"vide", b"soun", b"sbtl", b"subt", b"text", b"clcp", b"hint",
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
