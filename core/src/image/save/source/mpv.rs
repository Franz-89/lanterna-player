//! The pictures only libmpv decodes (WebP, AVIF, HEIC, TIFF, BMP, TGA...), at full size and upright,
//! the way the viewer shows them. A headless instance writes the first frame as a PNG; its colours are
//! the decoder's, with no colour management, so the numbers are those of the file (an ICC profile is
//! read from the container, see `containers`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::engine::mpv::{EndFileReason, Mpv, MpvEvent, MpvLib};
use crate::error::{CoreError, Result};
use crate::image::Sniffed;
use crate::image::orientation;
use crate::image::save::png_in::{self, Decoded};

/// How long one picture may take.
const TIMEOUT: Duration = Duration::from_secs(120);
static WORK: AtomicU64 = AtomicU64::new(0);

/// A folder for the frame, removed when this goes.
struct Work(PathBuf);

impl Work {
    fn new(parent: &Path) -> Result<Self> {
        let dir = parent.join(format!(
            "save-{}-{}",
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

/// The first frame of `path`, decoded by libmpv. `work` is a folder that exists, for the frame.
pub(super) fn decode(
    lib: &Arc<MpvLib>,
    path: &Path,
    sniffed: &Sniffed,
    work: &Path,
    cancel: &AtomicBool,
) -> Result<Decoded> {
    let folder = Work::new(work)?;
    let text = |p: &Path| {
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| CoreError::InvalidArgument("the path is not valid UTF-8".into()))
    };
    let opt = |k: &str, v: &str| (k.to_owned(), v.to_owned());
    let mut options = vec![
        opt("vo", "image"),
        opt("vo-image-format", "png"),
        opt("vo-image-png-compression", "1"),
        opt("vo-image-png-filter", "0"),
        opt("vo-image-high-bit-depth", "yes"),
        opt("vo-image-outdir", &text(&folder.0)?),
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
    if let Some(tiles) = sniffed.tiles {
        // mpv shows the tiles as they are stored, without tags (engine/player/mirror.rs).
        let mut filters = Vec::new();
        if orientation::is_mirrored(sniffed.orientation) {
            filters.push("vflip".to_owned());
        }
        let degrees = orientation::rotation(sniffed.orientation);
        filters.push(tiles.filter(degrees));
        options.push(opt("vf", &filters.join(",")));
    }
    let mpv = Mpv::new(Arc::clone(lib), &options)?;
    mpv.command(&["loadfile", &text(path)?, "replace"])?;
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
                break;
            }
            MpvEvent::Shutdown => return Err(CoreError::Shutdown),
            _ => {}
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }
        if began.elapsed() > TIMEOUT {
            return Err(CoreError::Io("decoding the picture timed out".into()));
        }
    }
    drop(mpv);
    let frame = std::fs::read_dir(&folder.0)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .max()
        .ok_or_else(|| CoreError::Io("the decoder gave no picture".into()))?;
    png_in::read(&frame)
}
