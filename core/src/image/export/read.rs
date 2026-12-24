//! The whole picture of a file, without the editor: what the save reads, for a worker that takes
//! one file after another. The work runs on one thread of its own, which a cancel can leave.

use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::common::priority;
use crate::convert::{Failure, Refusal};
use crate::engine::mpv::MpvLib;
use crate::error::CoreError;
use crate::image::convert::{DECODER_STACK_BYTES, ONE_THREAD_DECODER};
use crate::image::decoder::Decoder;
use crate::image::edit::{ColorSpace, PixelBuf};
use crate::image::format::ImageFormat;
use crate::image::save::{
    Carried, Dropped, Env, Extras, Found, OutputFormat, Profile, Source, carry, is_complete,
    read_source_file,
};

/// How often a read looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(20);
/// How long a cancelled read is waited for before it is left to end by itself.
const PATIENCE: Duration = Duration::from_millis(700);
/// What the folders of the readers are called, before the process and a number.
const FOLDER: &str = "picture-reader-";
/// A folder of a reader that nothing touched for this long is from a run that was killed.
const STALE: Duration = Duration::from_secs(24 * 3600);

/// Everything a new file can carry over.
pub(crate) struct Picture {
    /// Upright.
    pub pixels: PixelBuf,
    pub space: ColorSpace,
    pub profile: Profile,
    /// The TIFF payload of the EXIF block, with orientation 1.
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
    pub extras: Extras,
    /// The format of the file read.
    pub format: ImageFormat,
    /// What of the file is not in this.
    pub lost: Vec<Dropped>,
}

/// Kept by a worker: one silent libmpv, started at the first picture that needs it.
pub(crate) struct PictureReader {
    lib: Option<Arc<MpvLib>>,
    cache_dir: PathBuf,
    worker: Option<Worker>,
}

/// The thread that reads, and what it keeps between pictures.
struct Worker {
    pool: rayon::ThreadPool,
    kept: Kept,
}

/// What the reading thread takes with it for each picture. Left behind by a cancel, it goes when
/// the picture is done.
struct Kept {
    // Before the folder, which libmpv writes in until it is gone.
    decoder: RefCell<Option<Decoder>>,
    folder: Folder,
}

/// A folder of one reader, removed when this goes.
struct Folder(PathBuf);

impl Folder {
    fn new(parent: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(parent)?;
        sweep(parent);
        let path = parent.join(format!(
            "{FOLDER}{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    /// Removes what the converters made of the last picture. libmpv's folder stays: it empties it
    /// itself.
    fn clear(&self) {
        let Ok(entries) = std::fs::read_dir(&self.0) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with("decode-") {
                let _ = std::fs::remove_dir_all(entry.path())
                    .or_else(|_| std::fs::remove_file(entry.path()));
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Removes the folders that killed readers left in `parent`.
fn sweep(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry.file_name().to_string_lossy().starts_with(FOLDER)
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE));
        if stale {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

impl PictureReader {
    /// A reader that decodes with `mpv` what core cannot, and keeps its files in a folder of its
    /// own in `cache_dir`. Nothing is made before the first picture.
    pub fn new(mpv: Option<Arc<MpvLib>>, cache_dir: &Path) -> PictureReader {
        PictureReader {
            lib: mpv,
            cache_dir: cache_dir.to_path_buf(),
            worker: None,
        }
    }

    fn start(&self) -> Result<Worker, Failure> {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .stack_size(DECODER_STACK_BYTES)
            .thread_name(|_| ONE_THREAD_DECODER.into())
            .start_handler(|_| priority::lower_thread())
            .build()
            .map_err(|e| Failure::Tool(e.to_string()))?;
        let kept = Kept {
            decoder: RefCell::new(None),
            folder: Folder::new(&self.cache_dir)?,
        };
        Ok(Worker { pool, kept })
    }

    /// The picture at `path`, the first one of an animation. A set `cancel` ends the call within a
    /// second.
    pub fn read(&mut self, path: &Path, cancel: &AtomicBool) -> Result<Picture, Failure> {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::Cancelled);
        }
        let Worker { pool, kept } = match self.worker.take() {
            Some(worker) => worker,
            None => self.start()?,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (done, ended) = mpsc::sync_channel(1);
        pool.spawn({
            let (lib, path, stop) = (self.lib.clone(), path.to_path_buf(), Arc::clone(&stop));
            move || {
                let read = catch_unwind(AssertUnwindSafe(|| {
                    read_picture(&path, lib.as_ref(), &kept, &stop)
                }))
                .unwrap_or_else(|_| {
                    // Whatever libmpv was doing is not to be built on.
                    kept.decoder.replace(None);
                    Err(Failure::Tool("the picture decoder panicked".into()))
                });
                kept.folder.clear();
                // Nobody waits for a read that was cancelled: what it holds goes here.
                let _ = done.send((kept, read));
            }
        });
        let mut give_up = None;
        loop {
            match ended.recv_timeout(LOOK) {
                Ok((kept, read)) => {
                    self.worker = Some(Worker { pool, kept });
                    return if give_up.is_some() {
                        Err(Failure::Cancelled)
                    } else {
                        read
                    };
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Tool("the picture decoder stopped".into()));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancel.load(Ordering::Relaxed) {
                stop.store(true, Ordering::Relaxed);
                if Instant::now() > *give_up.get_or_insert_with(|| Instant::now() + PATIENCE) {
                    return Err(Failure::Cancelled);
                }
            }
        }
    }
}

/// The read itself, on the reader's thread.
fn read_picture(
    path: &Path,
    lib: Option<&Arc<MpvLib>>,
    kept: &Kept,
    cancel: &AtomicBool,
) -> Result<Picture, Failure> {
    // Opened first, so that a file that is gone or closed to us says so.
    std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Failure::Missing,
        _ => Failure::Refused(Refusal::Unreadable(e.to_string())),
    })?;
    let facts = super::look(path).map_err(Failure::Refused)?.facts;
    let format = facts.sniffed.format;
    if cut_short(path, format) {
        return Err(unreadable("the file is cut short"));
    }
    let by_core = matches!(format, ImageFormat::Jpeg | ImageFormat::Png);
    if lib.is_none() && !by_core && !format.needs_conversion() {
        return Err(Failure::Tool("libmpv is not available".into()));
    }
    let env = Env {
        cache_dir: &kept.folder.0,
        mpv: lib,
        cancel,
        kept: Some(&kept.decoder),
        whole: true,
    };
    let Source {
        pixels,
        space,
        profile,
        exif,
        extras,
        text_lost,
    } = read_source_file(path, &facts, &env).map_err(|error| match error {
        CoreError::Cancelled => Failure::Cancelled,
        CoreError::Unsupported(why) | CoreError::Io(why) => unreadable(&why),
        other => Failure::Tool(other.to_string()),
    })?;
    let mut found = Found {
        exif,
        lost: extras.lost.clone(),
    };
    found.lost.extend(text_lost);
    let size = (pixels.width(), pixels.height());
    let same_geometry = facts.sniffed.orientation == 1;
    // No limit of one format: what a new file cannot hold is for its writer.
    let Carried { dropped, exif, xmp } = carry(
        path,
        &facts,
        OutputFormat::Png,
        (size, same_geometry),
        found,
    );
    Ok(Picture {
        pixels,
        space,
        profile,
        exif,
        xmp: xmp.map(String::into_bytes),
        extras,
        format,
        lost: dropped,
    })
}

/// Whether a file whose decoder would give what there is as the whole picture is cut short. A JPEG
/// is looked at where it is read.
fn cut_short(path: &Path, format: ImageFormat) -> bool {
    match format {
        ImageFormat::Png => !is_complete(path, format),
        // Eight bytes end the pixels of a QOI file.
        ImageFormat::Qoi => {
            let mut end = [0; 8];
            let read = std::fs::File::open(path).and_then(|mut file| {
                file.seek(SeekFrom::End(-8))?;
                file.read_exact(&mut end)
            });
            read.is_err() || end != [0, 0, 0, 0, 0, 0, 0, 1]
        }
        _ => false,
    }
}

fn unreadable(why: &str) -> Failure {
    Failure::Refused(Refusal::Unreadable(why.into()))
}
