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

/// The streams of the MP4 or MOV file in `r` of `len` bytes that hold pictures or sound the file does
/// not show, by the numbers of `ffmpeg`, which counts the tracks as they come. What a decoder needs
/// before the first picture or sound does not count, nor does less than a picture.
pub(super) fn cut<R: Read + Seek>(r: &mut R, len: u64) -> Vec<i64> {
    let mut steps = 0;
    let Some(moov) = find_moov(r, len, &mut steps) else {
        return Vec::new();
    };
    let boxes = children(r, moov.content(), moov.end(), len, &mut steps, MAX_STEPS);
    let Some((movie_scale, _)) = find(&boxes, b"mvhd").and_then(|mvhd| parse_mvhd(r, &mvhd, len))
    else {
        return Vec::new();
    };
    let traks = boxes.iter().filter(|b| &b.kind == b"trak");
    (0..)
        .zip(traks)
        .filter(|(_, trak)| is_cut(r, trak, movie_scale, len, &mut steps).unwrap_or(false))
        .map(|(stream, _)| stream)
        .collect()
}

fn find(boxes: &[BoxHdr], kind: &[u8; 4]) -> Option<BoxHdr> {
    boxes.iter().find(|b| &b.kind == kind).copied()
}

/// `None` where the track does not say enough to tell.
fn is_cut<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    movie_scale: u32,
    len: u64,
    steps: &mut usize,
) -> Option<bool> {
    let mut list =
        |r: &mut R, parent: BoxHdr| children(r, parent.content(), parent.end(), len, steps, 32);
    let kids = list(r, *trak);
    let edts = list(r, find(&kids, b"edts")?);
    let elst = parse_elst(r, &find(&edts, b"elst")?, len)?;
    let mdia = list(r, find(&kids, b"mdia")?);
    let (scale, _) = parse_mvhd(r, &find(&mdia, b"mdhd")?, len)?;
    if scale == 0 || movie_scale == 0 {
        return None;
    }
    let track = track_entry(r, trak, len, steps, Walk::Lenient)?;
    match &track.handler? {
        b"vide" => {
            let times = Times::read(r, &track, len)?;
            let tick = i128::from(scale.div_ceil(movie_scale));
            let (start, end) = shown(&elst, scale, movie_scale, tick.max(times.step))?;
            // The first picture is over before the start, or another begins after the end, which is
            // rounded to the ticks of the movie.
            Some(
                times.second.is_some_and(|second| second <= start)
                    || end.is_some_and(|end| times.last >= end + tick),
            )
        }
        b"soun" => {
            let priming = (PRIMING * f64::from(scale)) as i128;
            let (start, _) = shown(&elst, scale, movie_scale, priming)?;
            // What follows the end is not handed on by `ffmpeg`, as no later packet needs it.
            Some(start > priming)
        }
        _ => None,
    }
}

/// From when to when a track is shown, in its own ticks; without an end, up to its last sample.
/// `None` with nothing shown.
fn shown(
    elst: &[ElstEntry],
    scale: u32,
    movie_scale: u32,
    gap: i128,
) -> Option<(i128, Option<i128>)> {
    // An empty edit only delays what follows.
    let mut parts = elst.iter().filter(|e| e.media_time >= 0).map(|e| {
        let start = i128::from(e.media_time);
        let ticks = u128::from(e.segment_duration) * u128::from(scale);
        let length = i128::try_from(ticks.div_ceil(u128::from(movie_scale))).ok()?;
        Some((start, (length > 0).then_some(start + length)))
    });
    let (start, mut end) = parts.next()??;
    for part in parts {
        let (next, until) = part?;
        match end {
            Some(at) if (next - at).abs() <= gap => end = until,
            // Something between the two is left out, or shown twice: as good as an end there.
            _ => break,
        }
    }
    Some((start, end))
}

/// When the pictures of a track are shown, in its ticks.
struct Times {
    /// The second one, in the order of showing.
    second: Option<i128>,
    last: i128,
    /// How long the first one decoded lasts.
    step: i128,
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
            step: stts.first().map_or(0, |run| i128::from(run.delta)),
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

    fn of(traks: &[Vec<u8>]) -> Vec<i64> {
        let moov = [clock(b"mvhd", 1000), traks.concat()].concat();
        let file = [boxed(b"ftyp", b"qt  \0\0\0\0"), boxed(b"moov", &moov)].concat();
        let len = file.len() as u64;
        cut(&mut Cursor::new(file), len)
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
            // In two parts with nothing between them.
            &[(2000, 80), (2000, 2080)],
        ] {
            assert_eq!(of(&[video(edits)]), [0i64; 0], "{edits:?}");
        }
        assert_eq!(of(&[]), [0i64; 0]);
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
            // In the middle.
            &[(1000, 80), (2000, 2080)],
        ] {
            assert_eq!(of(&[sound(&[]), video(edits)]), [1], "{edits:?}");
        }
    }

    #[test]
    fn sound_is_cut_by_more_than_its_decoder_needs() {
        for (start, expected) in [(1024, false), (2112, false), (5186, false), (48_000, true)] {
            let found = of(&[video(&[]), sound(&[(1000, start)])]);
            assert_eq!(found, if expected { vec![1] } else { vec![] }, "{start}");
        }
    }
}
