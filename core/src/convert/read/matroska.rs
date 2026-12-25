//! What mpv does not say of a Matroska file: the fonts attached to it, as it lists attachments only when
//! they are pictures, whether its video is see-through, how many pictures a second it really has, and
//! what it calls a codec mpv has no name for.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use crate::common::binary::bmff::MAX_STEPS;
use crate::common::binary::ebml::*;
use crate::common::binary::read_at;

const ID_ATTACHMENTS: u32 = 0x1941_A469;
const ID_ATTACHED_FILE: u32 = 0x61A7;
const ID_FILE_MIME_TYPE: u32 = 0x4660;
const ID_FILE_NAME: u32 = 0x466E;
const ID_VIDEO: u32 = 0xE0;
const ID_ALPHA_MODE: u32 = 0x53C0;
const ID_TIMESTAMP: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const SOUND: u64 = 2;
/// The seconds of a recording whose pictures are counted: its pace may change, as that of a screen
/// does.
const PACED: f64 = 10.0;
/// The codecs of sound `ffmpeg` knows in Matroska, but for PCM: how each name begins, and its own.
const SOUNDS: [(&str, &str); 23] = [
    ("A_AAC", "aac"),
    ("A_AC3", "ac3"),
    ("A_ALAC", "alac"),
    ("A_ATRAC/AT1", "atrac1"),
    ("A_DTS", "dts"),
    ("A_EAC3", "eac3"),
    ("A_FLAC", "flac"),
    ("A_MLP", "mlp"),
    ("A_MPEG/L1", "mp1"),
    ("A_MPEG/L2", "mp2"),
    ("A_MPEG/L3", "mp3"),
    ("A_OPUS", "opus"),
    ("A_QUICKTIME/QDMC", "qdmc"),
    ("A_QUICKTIME/QDM2", "qdm2"),
    ("A_REAL/14_4", "ra_144"),
    ("A_REAL/28_8", "ra_288"),
    ("A_REAL/ATRC", "atrac3"),
    ("A_REAL/COOK", "cook"),
    ("A_REAL/SIPR", "sipr"),
    ("A_TRUEHD", "truehd"),
    ("A_TTA1", "tta"),
    ("A_VORBIS", "vorbis"),
    ("A_WAVPACK4", "wavpack"),
];
/// Those whose name leaves the codec to what comes with it.
const TOLD_ELSEWHERE: [&str; 3] = ["A_MS/ACM", "A_QUICKTIME", "A_PCM"];
/// Longest `SeekHead`, MIME type and name that are read.
const MAX_SEEK_HEAD: u64 = 16 * 1024;
const MAX_TEXT: u64 = 1024;
/// Largest description of the tracks that is read.
const MAX_TRACKS: u64 = 4 * 1024 * 1024;

/// How many fonts are attached to the Matroska file in `r`, of `len` bytes; 0 when it is not one
/// or cannot be read. Only headers are read, not the files.
pub(super) fn attachments<R: Read + Seek>(r: &mut R, len: u64) -> usize {
    find(r, len).map_or(0, |(start, end)| count(r, start, end))
}

/// Whether the first video of the Matroska file in `r`, of `len` bytes, comes with how much is seen
/// through it, which VP8 and VP9 hold beside the picture.
pub(super) fn alpha<R: Read + Seek>(r: &mut R, len: u64) -> bool {
    let Some(tracks) = tracks(r, len) else {
        return false;
    };
    let mode = |(_, track): (u32, &[u8])| {
        let (_, video) = ebml_iter(track).take(256).find(|e| e.0 == ID_VIDEO)?;
        let mode = ebml_iter(video).take(256).find(|e| e.0 == ID_ALPHA_MODE);
        Some(mode.is_some_and(|(_, mode)| uint(mode) != 0))
    };
    ebml_iter(&tracks)
        .take(MAX_STEPS)
        .filter(|e| e.0 == ID_TRACK_ENTRY)
        .find_map(mode)
        .unwrap_or(false)
}

/// The codec of each sound track of the Matroska file in `r`, of `len` bytes, in their order: by the name
/// `ffmpeg` has for it, else by that of the file, which no decoder has. Empty where the name does not
/// tell.
pub(super) fn sounds<R: Read + Seek>(r: &mut R, len: u64) -> Vec<String> {
    let name = |(_, track): (u32, &[u8])| {
        let of = |id| ebml_iter(track).take(256).find(|e| e.0 == id);
        (uint(of(ID_TRACK_TYPE)?.1) == SOUND).then(|| {
            let name = of(ID_CODEC_ID).map_or(&[][..], |e| e.1);
            let name = String::from_utf8_lossy(&name[..name.len().min(64)]);
            let name = name.trim_end_matches('\0');
            let known = SOUNDS.iter().find(|(start, _)| name.starts_with(start));
            match known {
                Some((_, codec)) => codec.to_string(),
                None if TOLD_ELSEWHERE.iter().any(|start| name.starts_with(start)) => String::new(),
                None => name.to_string(),
            }
        })
    };
    let tracks = tracks(r, len).unwrap_or_default();
    ebml_iter(&tracks)
        .take(MAX_STEPS)
        .filter(|e| e.0 == ID_TRACK_ENTRY)
        .filter_map(name)
        .collect()
}

/// How many pictures a second the first video of the Matroska file in `r`, of `len` bytes, has on
/// average in its first [`PACED`] seconds, or in what [`MAX_STEPS`] elements hold, by their times: never 0.
/// Once `enough` says so, by those counted until then.
pub(super) fn pace<R: Read + Seek>(mut r: R, len: u64, enough: impl Fn() -> bool) -> Option<u32> {
    let r = &mut Near {
        pos: r.stream_position().ok()?,
        inner: BufReader::new(r),
    };
    let body = tracks(r, len)?;
    let video = ebml_iter(&body)
        .take(MAX_STEPS)
        .filter(|e| e.0 == ID_TRACK_ENTRY)
        .find(|(_, track)| ebml_iter(track).take(256).any(|e| e.0 == ID_VIDEO))?;
    let number = ebml_iter(video.1)
        .take(256)
        .find(|e| e.0 == ID_TRACK_NUMBER)?;
    // Numbers up to 126 take one byte, marked by its highest bit; larger ones are not looked for.
    let number = 0x80 | u8::try_from(uint(number.1)).ok().filter(|&n| n < 127)?;

    let (mut pos, end, _) = find_segment(r, len)?;
    let (mut scale, mut cluster) = (1_000_000, 0);
    let mut times: Vec<i64> = Vec::new();
    let seconds = |ticks: u64, scale: u64| ticks as f64 * scale as f64 / 1e9;
    for _ in 0..MAX_STEPS {
        let Some(e) = ebml_at(r, pos, end).filter(|_| !enough()) else {
            break;
        };
        let start = pos.checked_add(e.hdr)?;
        if matches!(e.id, ID_CLUSTER | ID_BLOCK_GROUP) {
            // What it holds comes next.
            pos = start;
            continue;
        }
        let Some(size) = e.size else { break };
        match e.id {
            ID_INFO => {
                let info = read_at(r, start, size.min(MAX_SEEK_HEAD), len)?;
                let said = ebml_iter(&info).find(|e| e.0 == ID_TIMESTAMP_SCALE);
                scale = said.map_or(scale, |e| uint(e.1));
            }
            ID_TIMESTAMP => cluster = uint(&read_at(r, start, size.min(8), len)?) as i64,
            ID_SIMPLE_BLOCK | ID_BLOCK if size > 4 => {
                let head = read_at(r, start, 3, len)?;
                if head[0] == number {
                    let time = i16::from_be_bytes([head[1], head[2]]);
                    let time = cluster.saturating_add(i64::from(time));
                    times.push(time);
                    if seconds(time.abs_diff(times[0]), scale) >= PACED {
                        break;
                    }
                }
            }
            _ => {}
        }
        pos = start.checked_add(size)?;
    }
    let span = times.iter().max()?.abs_diff(*times.iter().min()?);
    let seconds = seconds(span, scale);
    let pace = (times.len() - 1) as f64 / seconds;
    (seconds > 0.0).then(|| (pace.round() as u32).max(1))
}

/// A buffered reader that keeps what it holds when it is sent to a place close by.
struct Near<R> {
    inner: BufReader<R>,
    /// Where the next byte read comes from.
    pos: u64,
}

impl<R: Read> Read for Near<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl<R: Read + Seek> Seek for Near<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match to {
            // Files are shorter than the range of `i64`, so the difference fits.
            SeekFrom::Start(at) => {
                self.inner.seek_relative(at.wrapping_sub(self.pos) as i64)?;
                self.pos = at;
            }
            to => self.pos = self.inner.seek(to)?,
        }
        Ok(self.pos)
    }
}

/// The body of the `Tracks` element, which comes before the clusters.
fn tracks<R: Read + Seek>(r: &mut R, len: u64) -> Option<Vec<u8>> {
    let (mut pos, end, _) = find_segment(r, len)?;
    for _ in 0..MAX_STEPS {
        let e = ebml_at(r, pos, end).filter(|e| e.id != ID_CLUSTER)?;
        let (start, size) = (pos.checked_add(e.hdr)?, e.size?);
        if e.id == ID_TRACKS {
            return (size <= MAX_TRACKS)
                .then(|| read_at(r, start, size, len))
                .flatten();
        }
        pos = start.checked_add(size)?;
    }
    None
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
    fn a_video_beside_which_its_transparency_is_held_is_known() {
        let track = |mode: Option<u8>| {
            let mut video = element(0xB0, &[64]);
            video.extend(mode.map_or(Vec::new(), |mode| element(ID_ALPHA_MODE, &[mode])));
            let sound = element(ID_TRACK_ENTRY, &element(ID_TRACK_NUMBER, &[1]));
            let picture = element(ID_TRACK_ENTRY, &element(ID_VIDEO, &video));
            let tracks = element(ID_TRACKS, &[sound, picture].concat());
            file(&[tracks, element(ID_CLUSTER, &[0; 8])].concat())
        };
        for (mode, expected) in [(Some(1), true), (Some(0), false), (None, false)] {
            let bytes = track(mode);
            let len = bytes.len() as u64;
            assert_eq!(alpha(&mut Cursor::new(bytes), len), expected, "{mode:?}");
        }
        assert!(!alpha(&mut Cursor::new(b"nothing".to_vec()), 7));
    }

    #[test]
    fn sounds_are_named_as_ffmpeg_does_or_as_the_file() {
        let track = |kind: u8, codec: &str| {
            let kind = element(ID_TRACK_TYPE, &[kind]);
            let body = [kind, element(ID_CODEC_ID, codec.as_bytes())].concat();
            element(ID_TRACK_ENTRY, &body)
        };
        let tracks = [
            track(1, "V_VP9"),
            track(2, "A_AAC/MPEG4/LC"),
            track(2, "A_AC4"),
            track(17, "S_TEXT/UTF8"),
            track(2, "A_MS/ACM"),
            track(2, "A_REAL/COOK"),
        ];
        let bytes = file(&element(ID_TRACKS, &tracks.concat()));
        let len = bytes.len() as u64;
        let found = sounds(&mut Cursor::new(bytes), len);
        assert_eq!(found, ["aac", "A_AC4", "", "cook"]);
        assert_eq!(sounds(&mut Cursor::new(b"nothing".to_vec()), 7), [""; 0]);
    }

    #[test]
    fn the_pictures_a_second_are_counted() {
        let video = [element(ID_TRACK_NUMBER, &[2]), element(ID_VIDEO, &[])].concat();
        let tracks = element(ID_TRACKS, &element(ID_TRACK_ENTRY, &video));
        let block = |id, track: u8, time: i16| {
            let time = time.to_be_bytes();
            element(id, &[0x80 | track, time[0], time[1], 0, 9, 9])
        };
        // Two clusters of ten pictures 40 ms apart, with a sound beside each.
        let cluster = |at: u16| {
            let mut body = element(ID_TIMESTAMP, &at.to_be_bytes());
            for n in 0..10 {
                body.extend(block(ID_SIMPLE_BLOCK, 1, n));
                let picture = block(
                    if n % 2 == 0 {
                        ID_BLOCK
                    } else {
                        ID_SIMPLE_BLOCK
                    },
                    2,
                    n * 40,
                );
                body.extend(match n % 2 {
                    0 => element(ID_BLOCK_GROUP, &picture),
                    _ => picture,
                });
            }
            element(ID_CLUSTER, &body)
        };
        let of = |segment: &[Vec<u8>]| {
            let bytes = file(&segment.concat());
            let len = bytes.len() as u64;
            // As another reader left it.
            let mut source = Cursor::new(bytes);
            source.set_position(9);
            pace(source, len, || false)
        };
        assert_eq!(of(&[tracks.clone(), cluster(0), cluster(400)]), Some(25));
        // In ticks of half as long.
        let info = element(
            ID_INFO,
            &element(ID_TIMESTAMP_SCALE, &500_000u32.to_be_bytes()),
        );
        let faster = [info, tracks.clone(), cluster(0), cluster(400)];
        assert_eq!(of(&faster), Some(50));
        // A hundred pictures in the first second, then ten in each.
        let mut slowing = vec![tracks.clone()];
        for n in 0..10u16 {
            slowing.push(cluster(n * 40));
        }
        for n in 1..40u16 {
            let at = element(ID_TIMESTAMP, &(n * 1000).to_be_bytes());
            let pictures = (0..10).map(|n| block(ID_SIMPLE_BLOCK, 2, n * 100));
            let body: Vec<_> = [at].into_iter().chain(pictures).collect();
            slowing.push(element(ID_CLUSTER, &body.concat()));
        }
        assert_eq!(of(&slowing), Some(19));
        // Told to stop on the way, it goes by the hundred of the first second; at once, by none.
        let bytes = file(&slowing.concat());
        let stopped = |after: usize| {
            let steps = std::cell::Cell::new(0);
            let enough = || steps.replace(steps.get() + 1) >= after;
            pace(Cursor::new(&bytes), bytes.len() as u64, enough)
        };
        assert!(stopped(250) > Some(100), "{:?}", stopped(250));
        assert_eq!(stopped(0), None);
        assert_eq!(of(&[tracks]), None);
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
