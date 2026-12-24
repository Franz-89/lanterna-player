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
use crate::image::orientation;
use crate::image::save::orient;
use crate::image::save::png_in::{self, Decoded};

/// The hook in which the video track is chosen.
const HOOK: &str = "on_preloaded";
/// How long one picture may take.
const TIMEOUT: Duration = Duration::from_secs(120);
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
}

/// The track of mpv's `list` that holds `which`.
fn track_of(list: &MpvNode, which: Which) -> Option<i64> {
    let number = |t: &MpvNode, name: &str| t.get(name).and_then(MpvNode::as_i64);
    let is = |t: &MpvNode| match which {
        Which::Main => false,
        Which::Item(item) => number(t, "src-id") == Some(i64::from(item)),
        Which::Joined((width, height)) => {
            number(t, "src-id").is_none()
                && number(t, "demux-w") == Some(i64::from(width))
                && number(t, "demux-h") == Some(i64::from(height))
        }
    };
    let video = |t: &&MpvNode| t.get("type").and_then(MpvNode::as_str) == Some("video");
    let mut tracks = list.as_array()?.iter().filter(video);
    number(tracks.find(|t| is(t))?, "id")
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
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }
        while !matches!(self.mpv.wait_event(Duration::ZERO), MpvEvent::None) {}
        play(&self.mpv, path, sniffed, Which::Main, true, cancel)?;
        // Idle, libmpv has closed its video output, so the frame is whole.
        let began = Instant::now();
        while !self.mpv.get_property_bool("idle-active")? {
            if began.elapsed() > TIMEOUT {
                return Err(CoreError::Io("decoding the picture timed out".into()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let decoded = read_frame(&self.folder.0, sniffed, Which::Main, true);
        for entry in std::fs::read_dir(&self.folder.0)?.flatten() {
            std::fs::remove_file(entry.path())?;
        }
        decoded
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
    Ok(mpv)
}

/// Has `mpv`, made by [`start`], write the frame of the picture `which` of `path`.
fn play(
    mpv: &Mpv,
    path: &Path,
    sniffed: &Sniffed,
    which: Which,
    upright: bool,
    cancel: &AtomicBool,
) -> Result<()> {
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
    mpv.command(&["loadfile", text(path)?, "replace"])?;
    let began = Instant::now();
    loop {
        match mpv.wait_event(Duration::from_millis(50)) {
            MpvEvent::EndFile { reason, error } => {
                if reason == EndFileReason::Error {
                    return Err(CoreError::Unsupported(format!(
                        "the picture cannot be decoded: {}",
                        error.unwrap_or_default()
                    )));
                }
                return Ok(());
            }
            MpvEvent::Shutdown => return Err(CoreError::Shutdown),
            MpvEvent::Hook { id, .. } => {
                if which != Which::Main {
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
            return Err(CoreError::Io("decoding the picture timed out".into()));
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
    let mut decoded = png_in::read(&frame)?;
    // Without the turn, libmpv still makes the flipping of the rows that is its part of a mirror: it
    // is taken back. A picture in tiles gets neither from libmpv.
    let single = matches!(which, Which::Item(_)) || which == Which::Main && sniffed.tiles.is_none();
    if !upright && single && orientation::is_mirrored(sniffed.orientation) {
        // EXIF orientation 4 flips the rows.
        decoded.pixels = orient::upright(decoded.pixels, 4)?;
    }
    Ok(decoded)
}
