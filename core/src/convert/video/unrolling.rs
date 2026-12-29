//! An original of a 360° camera made into an equirectangular video: one `ffmpeg` decodes the lens
//! pictures, core remaps them, and the `ffmpeg` that encodes takes them on its standard input.

use std::ffi::OsString;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use super::super::read::{Lenses, Lie, MediaFacts};
use super::super::{Failure, Refusal};
use super::{MOST_FPS, USUAL_FPS};
use crate::common::priority;
use crate::common::process::{
    Ended, Feed, Source, UNREADABLE, file_arg, run_progress_feeding, spawn_source,
};
use crate::common::util::lock;
use crate::video360::alignment::{level_rotation, level_track, video};
use crate::video360::horizon::UpTrack;
use crate::video360::projection::{DualFisheye, Rotation};
use crate::video360::unroll::{Map, Sample, Unroller};

mod matroska;
mod png;
#[cfg(test)]
mod tests;

/// Frames that are on their way between two threads of the pipeline.
const FRAMES: usize = 3;
/// About the bytes the decoding `ffmpeg` holds for each pixel of the lenses, of 8 bits and of more.
const DECODER: (u64, u64) = (80, 112);

/// How the video of a plan is made of the lenses of its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unroll {
    lie: Lie,
    /// Width and height of one lens picture.
    lens: (u32, u32),
    ten_bit: bool,
    /// Pictures and the seconds they take: the rate of the new video, which is constant.
    pub(super) rate: (u32, u32),
}

impl Unroll {
    pub(super) fn new(lenses: &Lenses, ten_bit: bool, fps: Option<f64>) -> Unroll {
        Unroll {
            lie: lenses.lie.clone(),
            lens: lenses.size,
            ten_bit,
            rate: rate(fps.filter(|&fps| fps > 0.0).unwrap_or(USUAL_FPS)),
        }
    }

    /// The bytes the runs and the frames between them take.
    pub(crate) fn memory(&self) -> u64 {
        let source = 2 * u64::from(self.lens.0) * u64::from(self.lens.1);
        let (width, height) = Unroller::size_for(self.source());
        let made = u64::from(width) * u64::from(height);
        let bytes = if self.ten_bit { 2 } else { 1 };
        let frames = (source + made) * 3 / 2 * bytes * FRAMES as u64;
        source * if self.ten_bit { DECODER.1 } else { DECODER.0 } + frames
    }

    /// The size of the two lens pictures side by side.
    fn source(&self) -> (u32, u32) {
        (2 * self.lens.0, self.lens.1)
    }

    /// The arguments of the run that decodes `source`. Its output is one gray picture for each
    /// frame, as PNG that is not compressed: the luma, and below it the two chroma planes side by
    /// side. Ten bits come out in the high bits of sixteen.
    fn decoder(&self, source: &Path) -> Vec<OsString> {
        let mut args = Vec::new();
        let (inputs, lenses): (Vec<&Path>, &str) = match &self.lie {
            Lie::Files([first, second]) => (vec![first, second], "[0:V:0][1:V:0]hstack,"),
            Lie::Tracks => (vec![source], "[0:V:0][0:V:1]hstack,"),
            Lie::SideBySide => (vec![source], "[0:V:0]"),
        };
        for input in inputs {
            args.extend(["-noautorotate".into(), "-i".into(), file_arg(input)]);
        }
        let (pictures, seconds) = self.rate;
        let (pixels, gray) = match self.ten_bit {
            true => ("yuv420p10le", "gray16be"),
            false => ("yuv420p", "gray"),
        };
        // Said to be of the full range, the samples are not scaled into it for PNG.
        let graph = format!(
            "{lenses}fps=fps={pictures}/{seconds}:start_time=0,format={pixels},\
             extractplanes=y+u+v[y][u][v];[u][v]hstack[c];[y][c]vstack,setparams=range=pc,\
             format={gray}[o]"
        );
        args.extend(["-filter_complex".into(), graph.into()]);
        let rest = [
            "-map",
            "[o]",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "png",
            "-compression_level",
            "0",
            "-pred",
            "none",
            "-f",
            "image2pipe",
            "pipe:1",
        ];
        args.extend(rest.map(OsString::from));
        args
    }
}

/// The rate of `fps` as a ratio: the rates of television exactly.
fn rate(fps: f64) -> (u32, u32) {
    let fps = fps.clamp(1.0, MOST_FPS);
    let near = |of: f64| (fps - of).abs() < 0.005;
    let television = (fps * 1.001).round();
    if near(fps.round()) {
        (fps.round() as u32, 1)
    } else if near(television / 1.001) {
        (television as u32 * 1000, 1001)
    } else {
        ((fps * 1000.0).round() as u32, 1000)
    }
}

/// The facts of the sphere that is made of the camera original of `facts`, which the plan of any
/// video is then made from.
pub(super) fn unrolled(facts: &MediaFacts, lenses: &Lenses) -> MediaFacts {
    let mut sphere = facts.clone();
    sphere.bytes = lenses.bytes;
    // Some cameras write a text track of their own, which says nothing to who watches.
    sphere.media.subtitles.clear();
    if let Some(picture) = &mut sphere.media.video {
        let (width, height) = lenses.size;
        (picture.width, picture.height) = Unroller::size_for((2 * width, height));
    }
    let video = &mut sphere.video_facts;
    video.rotation = 0;
    video.pixel_aspect = None;
    video.interlaced = false;
    video.spherical = true;
    video.bitrate = lenses
        .bitrate
        .or_else(|| video.bitrate.map(|rate| rate.saturating_mul(2)));
    // The second lens is in the picture, not left behind.
    if lenses.lie == Lie::Tracks {
        video.other_videos = video.other_videos.saturating_sub(1);
    }
    sphere
}

/// What the frames of one conversion are remapped with.
pub(crate) struct Unrolling {
    unroll: Unroll,
    source: PathBuf,
    lenses: DualFisheye,
    track: Option<Arc<UpTrack>>,
}

impl Unrolling {
    /// Reads where the lenses of `source` are and how the camera was held, which reads the whole
    /// record of its motion.
    pub(crate) fn of(
        unroll: &Unroll,
        source: &Path,
        cancel: &AtomicBool,
    ) -> Result<Unrolling, Failure> {
        let cancelled = || cancel.load(Ordering::SeqCst);
        let lenses = video(source).ok_or_else(|| {
            Failure::Refused(Refusal::Unreadable("the lenses cannot be read".into()))
        })?;
        let track = level_track(source, &cancelled).map(Arc::new);
        if cancelled() {
            return Err(Failure::Cancelled);
        }
        Ok(Unrolling {
            unroll: unroll.clone(),
            source: source.to_path_buf(),
            lenses,
            track,
        })
    }

    /// Like [`run_progress_feeding`] on `line`, the run that encodes, which is fed with the frames
    /// of the sphere. The error of the decoding or the remapping is that of the whole.
    pub(crate) fn run(
        &self,
        program: &Path,
        line: &[OsString],
        stall: Duration,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Ended, String> {
        let (source, out) = spawn_source(program, self.unroll.decoder(&self.source))?;
        let kill = source.killer();
        let stopped = Arc::new(AtomicBool::new(false));
        let result = Arc::new(Mutex::new(None));
        let job = Job {
            lenses: self.lenses,
            track: self.track.clone(),
            size: self.unroll.source(),
            rate: self.unroll.rate,
            stopped: Arc::clone(&stopped),
        };
        let ten_bit = self.unroll.ten_bit;
        let said = Arc::clone(&result);
        let feed = Feed {
            write: Box::new(move |stdin| {
                let result = match ten_bit {
                    true => job.pump::<u16>(source, out, stdin),
                    false => job.pump::<u8>(source, out, stdin),
                };
                *lock(&said) = result;
            }),
            stop: Box::new(move || {
                stopped.store(true, Ordering::SeqCst);
                kill();
            }),
        };
        let run = run_progress_feeding(program, line, feed, stall, cancel, on_time);
        match (lock(&result).take(), run) {
            (Some(Err(error)), _) => Err(error),
            (None, Ok(_)) => Err("not every picture was written".into()),
            (_, run) => run,
        }
    }
}

/// A sample of a frame as it comes out of the decoder and goes into the encoder.
trait Pixel: Sample + 'static {
    const BYTES: usize;
    const MOST: Self;

    /// Takes a row of a PNG, of [`Pixel::BYTES`] for each sample.
    fn from_png(row: &[u8], into: &mut [Self]);

    /// `frame` as raw video holds it, in `scratch` where it has to be written anew.
    fn raw<'a>(frame: &'a [Self], scratch: &'a mut Vec<u8>) -> &'a [u8];
}

impl Pixel for u8 {
    const BYTES: usize = 1;
    const MOST: u8 = 255;

    fn from_png(row: &[u8], into: &mut [u8]) {
        into.copy_from_slice(row);
    }

    fn raw<'a>(frame: &'a [u8], _: &'a mut Vec<u8>) -> &'a [u8] {
        frame
    }
}

impl Pixel for u16 {
    const BYTES: usize = 2;
    const MOST: u16 = 1023;

    fn from_png(row: &[u8], into: &mut [u16]) {
        for (value, bytes) in into.iter_mut().zip(row.as_chunks::<2>().0) {
            // The ten bits are the high ones, whatever the scaler put below them.
            *value = u16::from_be_bytes(*bytes) >> 6;
        }
    }

    fn raw<'a>(frame: &'a [u16], scratch: &'a mut Vec<u8>) -> &'a [u8] {
        scratch.resize(2 * frame.len(), 0);
        for (bytes, value) in scratch.as_chunks_mut::<2>().0.iter_mut().zip(frame) {
            *bytes = value.to_le_bytes();
        }
        scratch
    }
}

/// What the decoding thread hands on: a frame, or how the decoding ended.
enum Decoded<T> {
    Frame(Vec<T>),
    End(Result<(), String>),
}

struct Job {
    lenses: DualFisheye,
    track: Option<Arc<UpTrack>>,
    /// Of the two lens pictures side by side.
    size: (u32, u32),
    rate: (u32, u32),
    /// The run that encodes is over: what fails from then on says nothing.
    stopped: Arc<AtomicBool>,
}

impl Job {
    /// The level of the frame `n`: that of its time, else the one of the whole recording.
    fn level(&self, n: u64) -> Option<Rotation> {
        let (pictures, seconds) = self.rate;
        let time = n as f64 * f64::from(seconds) / f64::from(pictures);
        self.track
            .as_ref()
            .and_then(|track| level_rotation(track.at(time)))
            .or(self.lenses.level)
    }

    /// Reads, remaps and writes until the frames end, on three threads with a few frames that go
    /// round. `None` when the run that reads `stdin` ended first.
    fn pump<T: Pixel>(
        self,
        source: Source,
        out: ChildStdout,
        stdin: ChildStdin,
    ) -> Option<Result<(), String>> {
        let (width, height) = self.size;
        let lens_pixels = width as usize * height as usize;
        let (to_width, to_height) = Unroller::size_for(self.size);
        let made_pixels = to_width as usize * to_height as usize;

        let (empty, to_fill) = mpsc::channel();
        let (filled, decoded) = mpsc::sync_channel(FRAMES);
        let (spare, to_make) = mpsc::channel();
        let (made, to_write) = mpsc::sync_channel::<Vec<T>>(FRAMES);
        for _ in 0..FRAMES {
            let _ = empty.send(vec![T::default(); lens_pixels * 3 / 2]);
            let _ = spare.send(vec![T::default(); made_pixels * 3 / 2]);
        }
        let gray = (width, height * 3 / 2);
        thread::spawn(move || read::<T>(source, out, gray, to_fill, filled));
        let frame_of = (to_width, to_height);
        let rate = self.rate;
        let writer = thread::spawn(move || {
            priority::lower_thread();
            write::<T>(stdin, frame_of, rate, to_write, spare).is_ok()
        });

        let receive = || {
            decoded
                .recv()
                .unwrap_or_else(|_| Decoded::End(Err("the reading of the pictures stopped".into())))
        };
        let mut unroller = Unroller::new(self.lenses, self.size);
        let mut n = 0;
        let mut next = receive();
        let end = loop {
            let mut frame = match next {
                Decoded::Frame(frame) => frame,
                Decoded::End(end) => break end,
            };
            // A map serves for as long as the level does not change.
            let level = self.level(n);
            let map = unroller.map(level.as_ref());
            next = loop {
                let mut sphere = to_make.recv().ok()?;
                remap(&map, self.size, &frame, &mut sphere);
                let _ = empty.send(frame);
                made.send(sphere).ok()?;
                n += 1;
                match receive() {
                    Decoded::Frame(another) if self.level(n) == level => frame = another,
                    other => break other,
                }
            };
        };
        if end.is_err() && self.stopped.load(Ordering::SeqCst) {
            return None;
        }
        let end = end.and_then(|()| match n {
            0 => Err(format!("{UNREADABLE}no picture could be decoded")),
            _ => Ok(()),
        });
        drop(made);
        let written = writer.join().unwrap_or(false);
        match end {
            Ok(()) => written.then_some(Ok(())),
            error => Some(error),
        }
    }
}

/// Parses the pictures of the decoder into the frames that `empty` gives back.
fn read<T: Pixel>(
    source: Source,
    out: ChildStdout,
    (width, height): (u32, u32),
    empty: mpsc::Receiver<Vec<T>>,
    filled: mpsc::SyncSender<Decoded<T>>,
) {
    priority::lower_thread();
    let mut out = BufReader::with_capacity(1 << 16, out);
    let mut row = vec![0; width as usize * T::BYTES];
    let end = loop {
        let Ok(mut frame) = empty.recv() else { return };
        let into = |y: usize, row: &[u8]| {
            let width = width as usize;
            T::from_png(row, &mut frame[y * width..][..width]);
        };
        match png::read(
            &mut out,
            (width, height),
            8 * T::BYTES as u8,
            &mut row,
            into,
        ) {
            Ok(true) => {
                if filled.send(Decoded::Frame(frame)).is_err() {
                    return;
                }
            }
            Ok(false) => {
                drop(out);
                break source.finish();
            }
            Err(e) => {
                // Let go of first: a run that still writes then ends.
                drop(out);
                let said = source.finish();
                break said.and(Err(format!("cannot read a picture: {e}")));
            }
        }
    };
    let _ = filled.send(Decoded::End(end));
}

/// The sphere of `frame`, both as I420 holds them, except that the chroma of `frame` lies with
/// `u` and `v` side by side.
fn remap<T: Pixel>(map: &Map<'_>, (width, height): (u32, u32), frame: &[T], sphere: &mut [T]) {
    let (width, height) = (width as usize, height as usize);
    let (to_width, to_height) = Unroller::size_for((width as u32, height as u32));
    let (to_width, to_height) = (to_width as usize, to_height as usize);
    let (luma, chroma) = frame.split_at(width * height);
    let (to_luma, to_chroma) = sphere.split_at_mut(to_width * to_height);
    let (to_u, to_v) = to_chroma.split_at_mut(to_width * to_height / 4);
    map.plane(luma, to_luma, (width, to_width), 1, false, T::MOST);
    for (from, to) in [(chroma, to_u), (&chroma[width / 2..], to_v)] {
        map.plane(from, to, (width, to_width / 2), 1, true, T::MOST);
    }
}

/// Writes the Matroska stream of the frames of `made`, which go back into `spare`.
fn write<T: Pixel>(
    mut stdin: ChildStdin,
    size: (u32, u32),
    (pictures, seconds): (u32, u32),
    made: mpsc::Receiver<Vec<T>>,
    spare: mpsc::Sender<Vec<T>>,
) -> std::io::Result<()> {
    let second = u64::from(seconds) * 1_000_000_000 / u64::from(pictures);
    stdin.write_all(&matroska::header(size, T::BYTES > 1, second))?;
    let mut scratch = Vec::new();
    for (n, frame) in (0u64..).zip(made) {
        // Microseconds, to the nearest one.
        let time =
            (n * u64::from(seconds) * 1_000_000 + u64::from(pictures) / 2) / u64::from(pictures);
        matroska::frame(&mut stdin, time, T::raw(&frame, &mut scratch))?;
        let _ = spare.send(frame);
    }
    stdin.flush()
}
