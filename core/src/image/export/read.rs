//! The whole picture of a file, without the editor: what the save reads, for a worker that takes
//! one file after another. The work runs on one thread of its own, which a cancel can leave.

use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::common::priority;
use crate::common::util::free_space;
use crate::convert::{Failure, Refusal, Size};
use crate::engine::mpv::MpvLib;
use crate::error::CoreError;
use crate::image::convert::{DECODER_STACK_BYTES, ONE_THREAD_DECODER, check_dimensions};
use crate::image::decoder::{BROKEN_FRAME, Decoder, NOT_DECODED, TIMED_OUT};
use crate::image::edit::{ColorSpace, PixelBuf, Samples, picture_samples};
use crate::image::format::ImageFormat;
use crate::image::orientation::swaps_sides;
use crate::image::save::{
    Carried, Dropped, Env, Extras, Found, OutputFormat, Profile, Source, carry, read_source_file,
    read_still_webp, rescale,
};
use crate::video360::projection::{self, DualFisheye};
use crate::video360::unroll::Unroller;

use super::metadata::panorama_xmp;
use super::resize::{curve_of, shrink};

/// How often a read looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(20);
/// How long a cancelled read is waited for before it is left to end by itself.
const PATIENCE: Duration = Duration::from_millis(700);
/// What the folders of the readers are called, before the process and a number.
const FOLDER: &str = "picture-reader-";
/// The file in the folder of a reader that is locked as long as its program runs.
const LOCK: &str = "lock";
/// A folder of a reader without that file that nothing touched for this long is left over.
const STALE: Duration = Duration::from_secs(24 * 3600);
/// Room a frame needs beyond its samples.
const SPARE: u64 = 16 * 1024 * 1024;

/// Everything a new file can carry over.
pub(crate) struct Picture {
    /// Upright.
    pub pixels: PixelBuf,
    pub space: ColorSpace,
    pub profile: Profile,
    /// The TIFF payload of the EXIF block, with orientation 1.
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
    /// The reader remapped the two lenses into a full sphere.
    pub unrolled: bool,
    pub extras: Extras,
    /// The format of the file read.
    pub format: ImageFormat,
    /// What of the file is not in this.
    pub lost: Vec<Dropped>,
    /// The file has more than 8 bits for each sample, whether or not the pixels here do.
    pub sixteen: bool,
    /// The file has more pictures than this one.
    pub animated: bool,
    /// Whether `space` is what `profile` says: else the pixels are right only beside `profile`.
    pub followed: bool,
    /// What the file says of its colours was left out.
    pub profile_lost: bool,
}

impl Picture {
    /// Whether every pixel is opaque. libmpv gives an alpha channel also to pictures that have no
    /// transparency (a lossless WebP), so the number of channels does not say.
    pub fn opaque(&self) -> bool {
        if self.pixels.channels() != 4 {
            return true;
        }
        match self.pixels.samples() {
            Samples::Eight(v) => v.iter().skip(3).step_by(4).all(|a| *a == u8::MAX),
            Samples::Sixteen(v) => v.iter().skip(3).step_by(4).all(|a| *a == u16::MAX),
        }
    }
}

/// Kept by a worker: one silent libmpv, started at the first picture that needs it.
pub(crate) struct PictureReader {
    lib: Option<Arc<MpvLib>>,
    cache_dir: PathBuf,
    worker: Option<Worker>,
    /// What says the free space of a volume.
    pub(super) free_space: fn(&Path) -> Option<u64>,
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
pub(super) struct Folder(pub(super) PathBuf, Option<File>);

impl Folder {
    fn new(parent: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self::numbered(parent, &NEXT)
    }

    /// A new folder in `parent`, with the first free number from `next` on.
    pub(super) fn numbered(parent: &Path, next: &AtomicU64) -> std::io::Result<Self> {
        std::fs::create_dir_all(parent)?;
        sweep(parent);
        let path = loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("{FOLDER}{}-{number}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => break path,
                // In use: `sweep` took the left over ones away. The programs of two containers
                // that share a cache may have the same number.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        };
        // Locked before it has its name, or another reader could take it for left over.
        let new = path.join("lock.new");
        let lock = File::create(&new)?;
        lock.try_lock().map_err(std::io::Error::from)?;
        std::fs::rename(&new, path.join(LOCK))?;
        Ok(Self(path, Some(lock)))
    }

    /// Removes what the converters made of the last picture. libmpv's folder stays: it empties it
    /// itself.
    fn clear(&self) {
        let Ok(entries) = std::fs::read_dir(&self.0) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name != LOCK && !name.to_string_lossy().starts_with("decode-") {
                let _ = std::fs::remove_dir_all(entry.path())
                    .or_else(|_| std::fs::remove_file(entry.path()));
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(self.1.take());
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Removes the folders that killed readers left in `parent`.
fn sweep(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(FOLDER) {
            continue;
        }
        let left_over = match File::open(entry.path().join(LOCK)) {
            // Free when the program that held it is gone.
            Ok(lock) => lock.try_lock().is_ok(),
            Err(_) => entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE)),
        };
        if left_over {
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
            free_space,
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

    /// The picture at `path`, the first one of an animation, at its own size.
    #[cfg(test)]
    pub fn read(&mut self, path: &Path, cancel: &AtomicBool) -> Result<Picture, Failure> {
        self.read_sized(path, Size::Original, cancel)
    }

    /// The picture at `path`, the first one of an animation, made smaller where `size` asks for
    /// it; its metadata says the size it has here. A set `cancel` ends the call within a second.
    pub fn read_sized(
        &mut self,
        path: &Path,
        size: Size,
        cancel: &AtomicBool,
    ) -> Result<Picture, Failure> {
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
            let free_space = self.free_space;
            move || {
                let read = catch_unwind(AssertUnwindSafe(|| {
                    read_picture(&path, size, lib.as_ref(), &kept, &stop, free_space)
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
    size: Size,
    lib: Option<&Arc<MpvLib>>,
    kept: &Kept,
    cancel: &AtomicBool,
    free_space: fn(&Path) -> Option<u64>,
) -> Result<Picture, Failure> {
    // Opened first, so that a file that is gone or closed to us says so.
    File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Failure::Missing,
        _ => Failure::Refused(Refusal::Unreadable(e.to_string())),
    })?;
    let looked = super::look(path).map_err(Failure::Refused)?;
    let facts = looked.facts;
    let format = facts.sniffed.format;
    let header = super::header::read(path, format);
    let declared = looked.jpeg.and_then(|jpeg| jpeg.size).or(header.size);
    // Before anything decodes a picture that could not be held.
    if let Some((width, height)) = declared {
        check_dimensions(width, height).map_err(failure_of)?;
    }
    if cut_short(path, format) {
        return Err(unreadable("the file is cut short"));
    }
    let by_core = matches!(format, ImageFormat::Jpeg | ImageFormat::Png);
    let env = Env {
        cache_dir: &kept.folder.0,
        mpv: lib,
        cancel,
        kept: Some(&kept.decoder),
        whole: true,
        converting: true,
    };
    let Source {
        pixels,
        space,
        profile,
        exif,
        mut extras,
        text_lost,
        followed,
        profile_lost,
    } = match (format == ImageFormat::Webp)
        .then(|| read_still_webp(path, &facts, &env))
        .flatten()
    {
        Some(read) => read,
        None => {
            if lib.is_none() && !by_core && !format.needs_conversion() {
                return Err(Failure::Tool("libmpv is not available".into()));
            }
            read_source_file(path, &facts, &env)
        }
    }
    .map_err(|error| {
        let (width, height) = declared.unwrap_or((0, 0));
        let frame = u64::from(width) * u64::from(height) * 8 + SPARE;
        failure_after(error, frame, || free_space(&kept.folder.0))
    })?;
    let animated = super::frames(path, &facts) > 1;
    let pages = format == ImageFormat::Tiff && super::header::has_pages(path);
    // The first of several pictures may well be blank, whatever the others hold.
    if !by_core && !animated && !pages && super::whole::is_missing(path, &pixels) {
        return Err(Failure::Refused(Refusal::Unsupported(
            "the decoder gave a picture of one colour for a file that holds more".into(),
        )));
    }
    if facts.sniffed.tiles.is_some() && is_one_tile(declared, (pixels.width(), pixels.height())) {
        return Err(Failure::Refused(Refusal::Unsupported(
            "libmpv does not join the tiles of this picture".into(),
        )));
    }
    let mut found = Found {
        exif,
        lost: extras.lost.clone(),
    };
    found.lost.extend(text_lost);
    if pages {
        found.lost.push(Dropped::OtherPictures);
    }
    // The print size of a PNG comes with its chunks.
    if let Some((mut x, mut y)) = super::header::print_size(path, format) {
        if swaps_sides(facts.sniffed.orientation) {
            std::mem::swap(&mut x, &mut y);
        }
        extras.png.pixel_dims = Some(png::PixelDimensions {
            xppu: x,
            yppu: y,
            unit: png::Unit::Meter,
        });
    }
    // Once the source has passed its checks, and before the metadata, which says the new size.
    let lenses =
        projection::detect_with_meta(path, &facts.meta).and_then(|projection| projection.lenses);
    let unrolled = lenses.is_some();
    let pixels = match lenses {
        Some(lenses) => unroll(pixels, lenses, cancel)?,
        None => pixels,
    };
    let whole = (pixels.width(), pixels.height());
    let new_size = size.fit(whole);
    let pixels = match new_size {
        Some(to) => shrink(pixels, to, curve_of(&space, followed), cancel)?,
        None => pixels,
    };
    let size = (pixels.width(), pixels.height());
    let same_geometry = !unrolled && facts.sniffed.orientation == 1;
    // No limit of one format: what a new file cannot hold is for its writer.
    let mut carried = carry(
        path,
        &facts,
        OutputFormat::Png,
        (size, same_geometry),
        found,
    );
    // What is told in pixels stays true at the new scale.
    if new_size.is_some() && !unrolled {
        rescale(&mut carried, whole, size, same_geometry);
    }
    let Carried {
        mut dropped,
        exif,
        xmp,
    } = carried;
    let xmp = if unrolled {
        if xmp.is_some() && !dropped.contains(&Dropped::Xmp) {
            dropped.push(Dropped::Xmp);
        }
        Some(panorama_xmp(size).into_bytes())
    } else {
        xmp.map(String::into_bytes)
    };
    let sixteen = header.sixteen || matches!(pixels.samples(), Samples::Sixteen(_));
    Ok(Picture {
        sixteen,
        animated,
        pixels,
        space,
        profile,
        exif,
        xmp,
        unrolled,
        extras,
        format,
        lost: dropped,
        followed,
        profile_lost,
    })
}

fn unroll(pixels: PixelBuf, lenses: DualFisheye, cancel: &AtomicBool) -> Result<PixelBuf, Failure> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Failure::Cancelled);
    }
    let source = (pixels.width(), pixels.height());
    let channels = pixels.channels();
    if source.0 < 2 {
        return Err(unreadable("the fisheye image needs two lenses"));
    }
    let size = Unroller::size_for(source);
    check_dimensions(size.0, size.1).map_err(failure_of)?;
    let mut unroller = Unroller::new(lenses, source);
    let (width, height) = unroller.size();
    let map = unroller.map(lenses.level.as_ref());
    let strides = (source.0 as usize * channels, width as usize * channels);
    let convert = |bytes| picture_samples(width, height, channels, bytes).map_err(failure_of);
    let samples = match pixels.into_samples() {
        Samples::Eight(source) => {
            let mut output = zeroed(convert(1)?)?;
            map.plane(&source, &mut output, strides, channels, false, u8::MAX);
            Samples::Eight(output)
        }
        Samples::Sixteen(source) => {
            let mut output = zeroed(convert(2)?)?;
            map.plane(&source, &mut output, strides, channels, false, u16::MAX);
            Samples::Sixteen(output)
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(Failure::Cancelled);
    }
    PixelBuf::new(width, height, channels, samples).map_err(failure_of)
}

fn zeroed<T: Default + Clone>(len: usize) -> Result<Vec<T>, Failure> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| Failure::Tool("not enough memory".into()))?;
    out.resize(len, T::default());
    Ok(out)
}

/// Whether a picture in tiles came out as the first tile alone, as a libmpv before 0.42 gives it. A
/// picture may also lose a border to its clean aperture, never a quarter of itself.
pub(super) fn is_one_tile(declared: Option<(u32, u32)>, read: (u32, u32)) -> bool {
    let area = |(width, height)| u64::from(width) * u64::from(height);
    declared.is_some_and(|declared| area(read) * 4 <= area(declared) * 3)
}

/// Whether a file whose decoder would give what there is as the whole picture is cut short. A JPEG
/// is looked at where it is read, and the decoder of PNG wants every row.
pub(super) fn cut_short(path: &Path, format: ImageFormat) -> bool {
    match format {
        ImageFormat::Gif | ImageFormat::Psd | ImageFormat::Ico => {
            !super::whole::is_whole(path, format)
        }
        // Eight bytes end the pixels of a QOI file.
        ImageFormat::Qoi => {
            let mut end = [0; 8];
            let read = File::open(path).and_then(|mut file| {
                file.seek(SeekFrom::End(-8))?;
                file.read_exact(&mut end)
            });
            !super::whole::whole_of(read.map(|()| end == [0, 0, 0, 0, 0, 0, 0, 1]))
        }
        _ => false,
    }
}

/// [`failure_of`] a read that wrote in the cache, where a full volume is not the file's fault:
/// the system says it, or libmpv left a broken frame and there is no room for a whole one. Any
/// other error is the file's, however full the volume is.
pub(super) fn failure_after(
    error: CoreError,
    frame: u64,
    free: impl FnOnce() -> Option<u64>,
) -> Failure {
    if let CoreError::Io(why) = &error {
        let broken = why.starts_with(BROKEN_FRAME);
        if no_room(why) || broken && free().is_some_and(|free| free < frame) {
            return Failure::DiskFull;
        }
    }
    failure_of(error)
}

/// Whether the text of a system error says that a volume had no room.
pub(super) fn no_room(why: &str) -> bool {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    let code = why
        .rsplit_once("(os error ")
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(code, _)| code.parse().ok());
    code.is_some_and(|code| {
        let kind = std::io::Error::from_raw_os_error(code).kind();
        matches!(kind, StorageFull | QuotaExceeded)
    })
}

/// What a failed decode means for the file. Only what the file holds makes it unreadable, and what
/// is not read by choice makes it one that cannot be converted.
pub(super) fn failure_of(error: CoreError) -> Failure {
    match error {
        CoreError::Cancelled => Failure::Cancelled,
        CoreError::Io(why) if why == TIMED_OUT => Failure::Stalled,
        CoreError::Io(why) if why.contains("panicked") || why.contains("memory") => {
            Failure::Tool(why)
        }
        CoreError::Unsupported(why) if !why.starts_with(NOT_DECODED) => {
            Failure::Refused(Refusal::Unsupported(why))
        }
        CoreError::Unsupported(why) | CoreError::Io(why) => unreadable(&why),
        other => Failure::Tool(other.to_string()),
    }
}

fn unreadable(why: &str) -> Failure {
    Failure::Refused(Refusal::Unreadable(why.into()))
}
