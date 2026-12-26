//! The pictures only libmpv decodes (WebP, AVIF, HEIC, TIFF, BMP, TGA...), at full size: upright, the
//! way the viewer shows them, or as they are stored. A headless instance writes the first frame as a
//! PNG; its colours are the decoder's, with no colour management, so the numbers are those of the file
//! (an ICC profile is read from the container). Besides the main picture it decodes the other pictures
//! of a HEIF file, such as a gain map.
//!
//! [`decode`] starts a libmpv for one picture. A [`Decoder`] is kept for one picture after another,
//! with one thread, so that several can work beside each other.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::engine::mpv::{EndFileReason, Mpv, MpvEvent, MpvLib, MpvNode};
use crate::error::{CoreError, Result};
use crate::image::Sniffed;
use crate::image::format::ImageFormat;
use crate::image::orientation;
use crate::image::save::orient;
use crate::image::save::png_in::{self, Decoded};

/// The hook in which the video track is chosen.
const HOOK: &str = "on_preloaded";
/// The hook in which the decoder can still be asked about the picture it decoded.
const LAST_HOOK: &str = "on_unload";
/// How long one picture may take.
const TIMEOUT: Duration = Duration::from_secs(120);
/// What the error of a picture that took longer says.
pub(crate) const TIMED_OUT: &str = "decoding the picture timed out";
/// What the error of a frame that libmpv began to write and that cannot be read back starts with.
pub(crate) const BROKEN_FRAME: &str = "the frame of the decoder is cut short";
/// How the text of the `Unsupported` error starts when libmpv fails on a file, damaged most often.
pub(crate) const NOT_DECODED: &str = "the picture cannot be decoded";
static WORK: AtomicU64 = AtomicU64::new(0);

/// A folder for the frame, removed when this goes.
struct Work(PathBuf);

impl Work {
    fn new(parent: &Path) -> Result<Self> {
        let dir = parent.join(format!(
            "decode-{}-{}",
            std::process::id(),
            WORK.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Which picture of the file is decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    /// The one the viewer shows.
    Main,
    /// Another picture of a HEIF file: the one of this item.
    Item(u32),
    /// Another picture of a HEIF file that is put together from tiles. mpv gives its track no item,
    /// so it is found by its size, which is not the main one's.
    Joined((u32, u32)),
    /// As `Joined`, told apart by its place among the pictures put together from tiles, in the
    /// order the file lists them: its size may be the main one's.
    Group(usize),
}

/// The track of mpv's `list` that holds `which`.
fn track_of(list: &MpvNode, which: Which) -> Option<i64> {
    let number = |t: &MpvNode, name: &str| t.get(name).and_then(MpvNode::as_i64);
    let is = |t: &MpvNode| match which {
        Which::Main | Which::Group(_) => false,
        Which::Item(item) => number(t, "src-id") == Some(i64::from(item)),
        Which::Joined((width, height)) => {
            number(t, "src-id").is_none()
                && number(t, "demux-w") == Some(i64::from(width))
                && number(t, "demux-h") == Some(i64::from(height))
        }
    };
    let video = |t: &&MpvNode| t.get("type").and_then(MpvNode::as_str) == Some("video");
    let mut tracks = list.as_array()?.iter().filter(video);
    let track = match which {
        Which::Group(nth) => tracks.filter(|t| number(t, "src-id").is_none()).nth(nth),
        _ => tracks.find(|t| is(t)),
    };
    number(track?, "id")
}

/// The first frame of the picture `which` of `path`, decoded by libmpv: `upright`, or its pixels as
/// they are stored, without the turn and the mirror. `sniffed` is what the file says of its main
/// picture; `work` is a folder that exists, for the frame.
pub(crate) fn decode(
    lib: &Arc<MpvLib>,
    path: &Path,
    sniffed: &Sniffed,
    which: Which,
    upright: bool,
    work: &Path,
    cancel: &AtomicBool,
) -> Result<Decoded> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CoreError::Cancelled);
    }
    let folder = Work::new(work)?;
    let mpv = start(lib, &folder.0, upright, false)?;
    play(&mpv, path, sniffed, which, upright, cancel)?;
    // The frame is whole once libmpv is gone.
    drop(mpv);
    read_frame(&folder.0, sniffed, which, upright)
}

/// A libmpv kept for one main picture after another, upright. It decodes with one thread and
/// writes its frame without compression, as it is read back at once. After an error it is not to
/// be used again.
pub(crate) struct Decoder {
    // Before the folder, which libmpv writes in until it is gone.
    mpv: Mpv,
    folder: Work,
}

impl Decoder {
    /// Starts libmpv; `work` is a folder that exists, for the frames.
    pub(crate) fn start(lib: &Arc<MpvLib>, work: &Path) -> Result<Self> {
        let folder = Work::new(work)?;
        let mpv = start(lib, &folder.0, true, true)?;
        Ok(Self { mpv, folder })
    }

    /// As [`decode`] of the main picture of `path`.
    pub(crate) fn decode(
        &mut self,
        path: &Path,
        sniffed: &Sniffed,
        cancel: &AtomicBool,
    ) -> Result<Decoded> {
        Ok(self.frame(path, sniffed, Which::Main, true, cancel)?.0)
    }

    /// As [`decode`] of another picture of `path`, its pixels as they are stored; `sniffed` says
    /// the turn and the mirror of that picture. A gray picture is written with the levels it is
    /// stored with: the number that comes with it, the bits of its samples, says that those are of
    /// the limited range.
    pub(crate) fn decode_stored(
        &mut self,
        path: &Path,
        sniffed: &Sniffed,
        which: Which,
        cancel: &AtomicBool,
    ) -> Result<(Decoded, Option<u32>)> {
        self.mpv.set_property_string("video-rotate", "no")?;
        let decoded = self.frame(path, sniffed, which, false, cancel);
        // Both hold for the files loaded after this one.
        self.mpv.set_property_string("video-rotate", "0")?;
        self.mpv.set_property_string("vid", "auto")?;
        decoded
    }

    fn frame(
        &mut self,
        path: &Path,
        sniffed: &Sniffed,
        which: Which,
        upright: bool,
        cancel: &AtomicBool,
    ) -> Result<(Decoded, Option<u32>)> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }
        while !matches!(self.mpv.wait_event(Duration::ZERO), MpvEvent::None) {}
        let limited = play(&self.mpv, path, sniffed, which, upright, cancel)?;
        // Idle, libmpv has closed its video output, so the frame is whole.
        let began = Instant::now();
        while !self.mpv.get_property_bool("idle-active")? {
            if cancel.load(Ordering::Relaxed) {
                return Err(CoreError::Cancelled);
            }
            if began.elapsed() > TIMEOUT {
                return Err(CoreError::Io(TIMED_OUT.into()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let decoded = read_frame(&self.folder.0, sniffed, which, upright);
        for entry in std::fs::read_dir(&self.folder.0)?.flatten() {
            std::fs::remove_file(entry.path())?;
        }
        Ok((decoded?, limited))
    }
}

fn text(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| CoreError::InvalidArgument("the path is not valid UTF-8".into()))
}

/// A silent libmpv that writes the first frame of what it loads into `folder`.
fn start(lib: &Arc<MpvLib>, folder: &Path, upright: bool, kept: bool) -> Result<Mpv> {
    let opt = |k: &str, v: &str| (k.to_owned(), v.to_owned());
    let mut options = vec![
        opt("vo", "image"),
        opt("vo-image-format", "png"),
        opt("vo-image-png-compression", if kept { "0" } else { "1" }),
        opt("vo-image-png-filter", "0"),
        opt("vo-image-high-bit-depth", "yes"),
        opt("vo-image-outdir", text(folder)?),
        opt("frames", "1"),
        opt("ao", "null"),
        opt("hwdec", "no"),
        opt("keep-open", "no"),
        opt("idle", "yes"),
        opt("terminal", "no"),
        opt("config", "no"),
        opt("sub", "no"),
        opt("audio", "no"),
        opt("ytdl", "no"),
    ];
    if kept {
        options.push(opt("vd-lavc-threads", "1"));
    }
    if !upright {
        options.push(opt("video-rotate", "no"));
    }
    let mpv = Mpv::new(Arc::clone(lib), &options)?;
    if kept {
        // Only a build with zimg has it.
        let _ = mpv.set_property_string("zimg-threads", "1");
    }
    mpv.hook_add(HOOK, 1)?;
    if kept {
        mpv.hook_add(LAST_HOOK, 1)?;
    }
    Ok(mpv)
}

/// The bits of the samples of the picture `mpv` holds, when it is a gray one of the limited range.
fn limited_gray(mpv: &Mpv) -> Option<u32> {
    let said = |name: &str| {
        mpv.get_property_string(&format!("video-dec-params/{name}"))
            .ok()
    };
    if said("colorlevels")? != "limited" {
        return None;
    }
    // `gray`, `gray10`, `gray12`.
    let format = said("pixelformat")?;
    let bits = format.strip_prefix("gray")?;
    Some(bits.parse().unwrap_or(8))
}

/// Has `mpv`, made by [`start`], write the frame of the picture `which` of `path`. On a kept one,
/// says what [`limited_gray`] does of that picture.
fn play(
    mpv: &Mpv,
    path: &Path,
    sniffed: &Sniffed,
    which: Which,
    upright: bool,
    cancel: &AtomicBool,
) -> Result<Option<u32>> {
    let mut filters = Vec::new();
    if which == Which::Main
        && let Some(tiles) = sniffed.tiles
    {
        // mpv shows the tiles as they are stored, without tags (engine/player/mirror.rs).
        if upright && orientation::is_mirrored(sniffed.orientation) {
            filters.push("vflip".to_owned());
        }
        let degrees = if upright {
            orientation::rotation(sniffed.orientation)
        } else {
            0
        };
        filters.push(tiles.filter(degrees));
    }
    mpv.set_property_string("vf", &filters.join(","))?;
    // A TGA has nothing at its start to be told by: left to guess, FFmpeg takes some for sound. It
    // is read as the picture it was found to be, and its name as a name, not as a pattern.
    let (demuxer, options) = if sniffed.format == ImageFormat::Tga {
        ("image2", "pattern_type=none")
    } else {
        ("", "")
    };
    mpv.set_property_string("demuxer-lavf-format", demuxer)?;
    mpv.set_property_string("demuxer-lavf-o", options)?;
    mpv.command(&["loadfile", text(path)?, "replace"])?;
    let began = Instant::now();
    let mut limited = None;
    loop {
        match mpv.wait_event(Duration::from_millis(50)) {
            MpvEvent::EndFile { reason, error } => {
                if reason == EndFileReason::Error {
                    return Err(CoreError::Unsupported(format!(
                        "{NOT_DECODED}: {}",
                        error.unwrap_or_default()
                    )));
                }
                return Ok(limited);
            }
            MpvEvent::Shutdown => return Err(CoreError::Shutdown),
            MpvEvent::Hook { id, name } => {
                if name == LAST_HOOK {
                    limited = limited_gray(mpv);
                } else if which != Which::Main {
                    let list = mpv.get_property_node("track-list")?;
                    let track = track_of(&list, which).ok_or_else(|| {
                        CoreError::Unsupported("the decoder does not find the picture".into())
                    })?;
                    mpv.set_property_i64("vid", track)?;
                }
                mpv.hook_continue(id)?;
            }
            _ => {}
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }
        if began.elapsed() > TIMEOUT {
            return Err(CoreError::Io(TIMED_OUT.into()));
        }
    }
}

/// The frame libmpv wrote into `folder`.
fn read_frame(folder: &Path, sniffed: &Sniffed, which: Which, upright: bool) -> Result<Decoded> {
    let frame = std::fs::read_dir(folder)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .max()
        .ok_or_else(|| CoreError::Io("the decoder gave no picture".into()))?;
    let mut decoded =
        png_in::read(&frame).map_err(|e| CoreError::Io(format!("{BROKEN_FRAME}: {e}")))?;
    // Without the turn, libmpv still makes the flipping of the rows that is its part of a mirror: it
    // is taken back. A picture in tiles gets neither from libmpv.
    let single = matches!(which, Which::Item(_)) || which == Which::Main && sniffed.tiles.is_none();
    if !upright && single && orientation::is_mirrored(sniffed.orientation) {
        // EXIF orientation 4 flips the rows.
        decoded.pixels = orient::upright(decoded.pixels, 4)?;
    }
    Ok(decoded)
}
