//! What a clip cut on a phone hides: an MP4 or MOV file says by the edit list of each track which part
//! of it is shown, and keeps the rest. Other containers have no such list, so a copy would show it all.

use std::io::{Read, Seek};

use crate::common::binary::bmff::tables::{
    ElstEntry, parse_ctts, parse_elst, parse_mvhd, parse_stts, sample_raw_pts,
};
use crate::common::binary::bmff::{
    BoxHdr, MAX_STEPS, TrackEntry, Walk, children, find_moov, track_entry,
};
use crate::common::binary::bytes::be32;
use crate::common::binary::read_at;

/// The first picture shown, and the last, are among this many at either end of a track: pictures are
/// stored in the order they are decoded, which B-frames keep close to that of showing.
const REORDERED: u64 = 32;
/// The start of a sound that is left out for the sake of its decoder is shorter than this, in
/// seconds: 2112 samples for AAC, 5186 for HE-AAC. The hundredth beyond is not heard.
const PRIMING: f64 = 0.15;

/// The streams of a file that hold more than it shows, by the numbers of `ffmpeg`, which counts the
/// tracks as they come.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Hidden {
    /// Those shown in one part, with something before it or after it.
    pub cut: Vec<i64>,
    /// Those shown in several parts, whether or not something is left out between them, and those whose
    /// list cannot be made out.
    pub in_parts: Vec<i64>,
}

/// What the edit lists of the MP4 or MOV file in `r` of `len` bytes hide. What a decoder needs before
/// the first picture or sound does not count, nor does less than a picture.
pub(super) fn hidden<R: Read + Seek>(r: &mut R, len: u64) -> Hidden {
    let mut found = Hidden::default();
    let mut steps = 0;
    let Some(moov) = find_moov(r, len, &mut steps) else {
        return found;
    };
    let boxes = children(r, moov.content(), moov.end(), len, &mut steps, MAX_STEPS);
    let Some((movie_scale, _)) = find(&boxes, b"mvhd").and_then(|mvhd| parse_mvhd(r, &mvhd, len))
    else {
        return found;
    };
    for (stream, trak) in (0..).zip(boxes.iter().filter(|b| &b.kind == b"trak")) {
        match shown(r, trak, movie_scale, len, &mut steps) {
            Shown::Whole => {}
            Shown::Cut => found.cut.push(stream),
            Shown::InParts => found.in_parts.push(stream),
        }
    }
    found
}

/// How much of a track is shown.
enum Shown {
    Whole,
    Cut,
    InParts,
}

fn find(boxes: &[BoxHdr], kind: &[u8; 4]) -> Option<BoxHdr> {
    boxes.iter().find(|b| &b.kind == kind).copied()
}

fn shown<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    movie_scale: u32,
    len: u64,
    steps: &mut usize,
) -> Shown {
    let mut list =
        |r: &mut R, parent: BoxHdr| children(r, parent.content(), parent.end(), len, steps, 32);
    let kids = list(r, *trak);
    let edts = find(&kids, b"edts").map_or_else(Vec::new, |edts| list(r, edts));
    let Some(elst) = find(&edts, b"elst") else {
        return Shown::Whole;
    };
    let Some(elst) = parse_elst(r, &elst, len) else {
        return Shown::InParts;
    };
    // An empty edit, of -1, only delays what follows.
    let mut parts = elst.iter().filter(|edit| edit.media_time != -1);
    match (parts.next(), parts.next()) {
        (Some(part), None) if part.media_time >= 0 => {
            match is_cut(r, trak, &kids, part, movie_scale, len, steps) {
                Some(true) => Shown::Cut,
                _ => Shown::Whole,
            }
        }
        (None, _) if elst.is_empty() => Shown::Whole,
        _ => Shown::InParts,
    }
}

/// Whether a track of which only `part` is shown has more. `None` where it does not say enough to tell.
fn is_cut<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    kids: &[BoxHdr],
    part: &ElstEntry,
    movie_scale: u32,
    len: u64,
    steps: &mut usize,
) -> Option<bool> {
    let mdia = find(kids, b"mdia")?;
    let mdia = children(r, mdia.content(), mdia.end(), len, steps, 32);
    let (scale, _) = parse_mvhd(r, &find(&mdia, b"mdhd")?, len)?;
    if scale == 0 || movie_scale == 0 {
        return None;
    }
    // In the ticks of the track; without a length, up to its last sample.
    let start = i128::from(part.media_time);
    let length = u128::from(part.segment_duration) * u128::from(scale);
    let length = i128::try_from(length.div_ceil(u128::from(movie_scale))).ok()?;
    let track = track_entry(r, trak, len, steps, Walk::Lenient)?;
    match &track.handler? {
        b"vide" => {
            let times = Times::read(r, &track, len)?;
            let tick = i128::from(scale.div_ceil(movie_scale));
            // The first picture is over before the start, or another begins after the end, which is
            // rounded to the ticks of the movie.
            Some(
                times.second.is_some_and(|second| second <= start)
                    || length > 0 && times.last >= start + length + tick,
            )
        }
        b"soun" => {
            let priming = (PRIMING * f64::from(scale)) as i128;
            // What follows the end is not handed on by `ffmpeg`, as no later packet needs it.
            Some(start > priming)
        }
        _ => None,
    }
}

/// When the pictures of a track are shown, in its ticks.
struct Times {
    /// The second one, in the order of showing.
    second: Option<i128>,
    last: i128,
}

impl Times {
    /// `None` for a track with no table of its pictures, as in a fragmented file.
    fn read<R: Read + Seek>(r: &mut R, track: &TrackEntry, len: u64) -> Option<Times> {
        let stts = parse_stts(r, &find(&track.stbl, b"stts")?, len)?;
        let ctts = match find(&track.stbl, b"ctts") {
            Some(ctts) => parse_ctts(r, &ctts, len)?,
            None => Vec::new(),
        };
        let sizes = find(&track.stbl, b"stsz").or_else(|| find(&track.stbl, b"stz2"))?;
        let count = u64::from(be32(&read_at(r, sizes.content() + 8, 4, len)?, 0)?);
        let timed: u64 = stts.iter().map(|run| u64::from(run.count)).sum();
        let count = count.min(timed);
        let tail = count.saturating_sub(REORDERED).max(REORDERED.min(count));
        let ends: Vec<u64> = (0..REORDERED.min(count)).chain(tail..count).collect();
        let (times, _) = sample_raw_pts(&ends, &stts, &ctts)?;
        let mut first: Vec<i128> = times.iter().take(REORDERED as usize).copied().collect();
        first.sort_unstable();
        Some(Times {
            second: first.get(1).copied(),
            last: times.iter().max().copied()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(body.len() + 8).unwrap();
        [&size.to_be_bytes()[..], kind, body].concat()
    }

    fn numbers(values: &[i64]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|&value| (value as u32).to_be_bytes())
            .collect()
    }

    /// A box of version 0 that lists `rows`.
    fn table(kind: &[u8; 4], rows: &[&[i64]]) -> Vec<u8> {
        let body = [numbers(&[0, rows.len() as i64]), numbers(&rows.concat())].concat();
        boxed(kind, &body)
    }

    /// `mvhd` or `mdhd`.
    fn clock(kind: &[u8; 4], scale: i64) -> Vec<u8> {
        boxed(kind, &numbers(&[0, 0, 0, scale, 0, 0]))
    }

    /// The edits are of a duration in the ticks of the movie, 1000 a second, and a start in those of
    /// the track.
    fn trak(handler: &[u8; 4], scale: i64, samples: &[&[u8]], edits: &[(i64, i64)]) -> Vec<u8> {
        let rows: Vec<[i64; 3]> = edits.iter().map(|&(d, t)| [d, t, 0x1_0000]).collect();
        let rows: Vec<&[i64]> = rows.iter().map(|row| &row[..]).collect();
        let hdlr = boxed(b"hdlr", &[&[0; 8][..], handler, &[0; 13]].concat());
        let minf = boxed(b"minf", &boxed(b"stbl", &samples.concat()));
        let mdia = boxed(b"mdia", &[clock(b"mdhd", scale), hdlr, minf].concat());
        let edts = boxed(b"edts", &table(b"elst", &rows));
        boxed(b"trak", &[edts, mdia].concat())
    }

    /// A hundred pictures, 25 a second in ticks of 1000, each shown 80 ms after it is decoded, but for
    /// every third, which is shown 80 ms later and the two that follow it 40 ms earlier.
    fn video(edits: &[(i64, i64)]) -> Vec<u8> {
        let order: Vec<[i64; 2]> = (0..100)
            .map(|n| {
                [
                    1,
                    if n % 3 == 1 {
                        160
                    } else if n == 0 {
                        80
                    } else {
                        40
                    },
                ]
            })
            .collect();
        let order: Vec<&[i64]> = order.iter().map(|row| &row[..]).collect();
        let samples = [
            table(b"stts", &[&[100, 40]]),
            table(b"ctts", &order),
            boxed(b"stsz", &numbers(&[0, 0, 100])),
        ];
        trak(b"vide", 1000, &samples.each_ref().map(|s| &s[..]), edits)
    }

    fn sound(edits: &[(i64, i64)]) -> Vec<u8> {
        trak(b"soun", 48_000, &[], edits)
    }

    fn of(traks: &[Vec<u8>]) -> Hidden {
        let moov = [clock(b"mvhd", 1000), traks.concat()].concat();
        let file = [boxed(b"ftyp", b"qt  \0\0\0\0"), boxed(b"moov", &moov)].concat();
        let len = file.len() as u64;
        hidden(&mut Cursor::new(file), len)
    }

    fn cut(streams: &[i64]) -> Hidden {
        Hidden {
            cut: streams.to_vec(),
            ..Hidden::default()
        }
    }

    fn in_parts(streams: &[i64]) -> Hidden {
        Hidden {
            in_parts: streams.to_vec(),
            ..Hidden::default()
        }
    }

    #[test]
    fn a_list_that_only_covers_the_delay_of_b_frames_cuts_nothing() {
        for edits in [
            &[][..],
            &[(4000, 80)],
            // Up to the end, whatever it is.
            &[(0, 80)],
            // From less than a picture later, and with an end cut short by the rounding.
            &[(3999, 100)],
            &[(3961, 80)],
            // Later than the sound.
            &[(500, -1), (4000, 80)],
        ] {
            assert_eq!(of(&[video(edits)]), Hidden::default(), "{edits:?}");
        }
        assert_eq!(of(&[]), Hidden::default());
    }

    #[test]
    fn a_picture_left_out_is_a_cut() {
        for edits in [
            // At the start, from one picture on.
            &[(3960, 120)][..],
            &[(1000, 2000)],
            &[(500, -1), (1000, 2000)],
            // At the end.
            &[(3900, 80)],
            &[(1000, 80)],
        ] {
            assert_eq!(of(&[sound(&[]), video(edits)]), cut(&[1]), "{edits:?}");
        }
    }

    #[test]
    fn a_track_of_several_parts_is_told_from_one_that_is_cut() {
        for edits in [
            // Something left out between them, nothing, something shown twice.
            &[(1000, 80), (2000, 2080)][..],
            &[(2000, 80), (2000, 2080)],
            &[(2000, 80), (2000, 80)],
            &[(500, -1), (1000, 80), (500, -1), (1000, 2080)],
            // No time that there is, and nothing shown at all.
            &[(4000, -80)],
            &[(500, -1)],
        ] {
            let found = of(&[sound(edits), video(edits)]);
            assert_eq!(found, in_parts(&[0, 1]), "{edits:?}");
        }
        // A list that says it is longer than it is.
        let mut broken = video(&[(4000, 80)]);
        let at = broken.windows(4).position(|w| w == b"elst").unwrap();
        broken[at + 8..at + 12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(of(&[broken]), in_parts(&[0]));
    }

    #[test]
    fn sound_is_cut_by_more_than_its_decoder_needs() {
        for (start, expected) in [(1024, false), (2112, false), (5186, false), (48_000, true)] {
            let found = of(&[video(&[]), sound(&[(1000, start)])]);
            assert_eq!(found, cut(if expected { &[1] } else { &[] }), "{start}");
        }
    }
}
