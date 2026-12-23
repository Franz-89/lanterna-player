//! Seek-preview thumbnails and embedded cover art.
//!
//! A second, headless libmpv instance (`vo=image`, JPEG output, `frames=1`) is driven from one
//! worker thread. For every request it plays a single frame starting at the wanted time
//! (`loadfile ... start=<secs>`); the VO writes `00000001.jpg` into a private work directory
//! and that file is then moved to its cache name. This works with the libmpv build in
//! `vendor/libmpv` (about 0.15-0.5 s per thumbnail, keyframe-accurate because of `hr-seek=no`).
//! `CoreError::Unsupported` is returned by the first job that needs mpv if the build lacks the image VO:
//! the second mpv starts lazily, so a generator that only serves 3D models never starts one.
//!
//! A 3D model gets its picture from core's CPU renderer (`model3d::render_still`) on the same worker, one
//! file at a time, with no mpv job; the time is ignored.

mod cache;

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::common::util::{file_key, fnv1a64, folder};
use crate::engine::mpv::{EndFileReason, Mpv, MpvEvent, MpvLib};
use crate::engine::player::{media_kind_from_tracks, parse_tracks};
use crate::error::{CoreError, Result};
use crate::media::profile::{Artwork, MediaProfile};
use crate::media::tracks::TrackKind;
use crate::media::{address, formats, split};
use crate::model3d;
use crate::video360::dji;
use crate::video360::gopro;
use crate::video360::insta360::open::mpv_quote;
use crate::video360::insta360::{self, Layout, TrailerInfo};
use crate::video360::projection::{DualFisheye, FisheyeLens};

/// Width/granularity of a cached thumbnail in seconds.
pub const BUCKET_SECS: u64 = 5;

/// The bucket a time falls in; a time that is negative or not a number falls in the first.
pub fn bucket_of(secs: f64) -> u64 {
    if secs.is_finite() && secs > 0.0 {
        secs as u64 / BUCKET_SECS
    } else {
        0
    }
}
const JOB_TIMEOUT: Duration = Duration::from_secs(15);
const WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const HOOK_PRELOADED: &str = "on_preloaded";
static INSTANCE: AtomicU64 = AtomicU64::new(0);

/// A 3D model file bigger than this gets no picture: loading it would take seconds and a great deal
/// of memory for a thumbnail.
pub const MAX_MODEL_BYTES: u64 = 300 * 1024 * 1024;
/// Size of the picture of a 3D model: the width of the video thumbnails, 16:9.
const MODEL_WIDTH: u32 = 320;
const MODEL_HEIGHT: u32 = 180;
/// The JPEG quality of the picture of a model (the one `vo=image` gets above).
const JPEG_QUALITY: u8 = 80;
/// Name of the cached picture of a model. The tag changes whenever the renderer's look does (the
/// pictures of an older look are then not served).
const MODEL_FILE: &str = "model-m3dv1.jpg";
/// Name of the picture of a model whose own files (a material library, a texture, a buffer) were
/// missing when it was drawn. The cache key follows the model file alone, so a picture of such a
/// model would stay flat for ever: this one is served for [`PARTIAL_TTL`] only, then drawn again.
const MODEL_PARTIAL_FILE: &str = "model-m3dv1-partial.jpg";
const PARTIAL_TTL: Duration = Duration::from_secs(600);
/// Models whose load failed are remembered (by cache name) so a start screen full of them does not
/// parse each again on every visit.
const MAX_REFUSED_MODELS: usize = 256;

#[derive(Clone, Copy)]
enum Request {
    Thumbnail(f64),
    CoverArt,
    /// The still picture of a 3D model, made by core's own renderer.
    Model,
}

struct Job {
    path: PathBuf,
    source: PathBuf,
    out: PathBuf,
    request: Request,
    tx: Sender<Result<Option<PathBuf>>>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    stop: bool,
}

impl Queue {
    /// Adds a job; the older ones waiting for the same file are answered `Cancelled`.
    fn push(&mut self, job: Job) {
        self.jobs.retain(|old| {
            if old.path == job.path {
                let _ = old.tx.send(Err(CoreError::Cancelled));
            }
            old.path != job.path
        });
        self.jobs.push_back(job);
    }
}

struct Inner {
    queue: Mutex<Queue>,
    cv: Condvar,
    /// The headless mpv cannot start (and will not): previews and covers cannot be made.
    mpv_failed: AtomicBool,
}

use crate::common::util::lock;

/// Produces and caches JPEG thumbnails and embedded cover art.
pub struct ThumbnailGenerator {
    cache_dir: PathBuf,
    inner: Arc<Inner>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// The split recording the last requested file belongs to: hovering the seek bar asks for many
    /// times of one file, and finding its parts lists the folder.
    recording: Mutex<Option<ResolvedRecording>>,
}

/// How long a resolved recording is reused (a recording still being written grows new parts).
const RECORDING_TTL: Duration = Duration::from_secs(10);

struct ResolvedRecording {
    path: PathBuf,
    at: Instant,
    /// `None`: the file is named like a part but belongs to no recording.
    found: Option<Arc<(split::Recording, f64)>>,
}

impl ThumbnailGenerator {
    /// Starts the worker thread. The headless mpv is started by the first job that needs it, so
    /// `new` does not fail for a libmpv without the image output: such a job fails instead.
    pub fn new(lib: Arc<MpvLib>, cache_dir: &Path) -> Result<ThumbnailGenerator> {
        let work = cache_dir.join(format!(
            "{}{}-{}",
            cache::WORK_PREFIX,
            std::process::id(),
            INSTANCE.fetch_add(1, Ordering::SeqCst)
        ));
        Self::spawn(Engine::new(lib, work), cache_dir)
    }

    fn spawn(engine: Engine, cache_dir: &Path) -> Result<ThumbnailGenerator> {
        std::fs::create_dir_all(cache_dir)?;
        let mut engine = engine;
        let inner = Arc::new(Inner {
            queue: Mutex::default(),
            cv: Condvar::new(),
            mpv_failed: AtomicBool::new(false),
        });
        let worker = Arc::clone(&inner);
        let cache_root = cache_dir.to_path_buf();
        let handle = std::thread::Builder::new()
            .name("lanterna-thumbs".into())
            .spawn(move || {
                // Before the first job, so no other write of this instance races the removal.
                cache::tidy(&cache_root);
                worker_loop(&worker, &mut engine);
                engine.finish();
            })
            .map_err(|e| CoreError::Io(e.to_string()))?;
        Ok(ThumbnailGenerator {
            cache_dir: cache_dir.to_path_buf(),
            inner,
            thread: Mutex::new(Some(handle)),
            recording: Mutex::new(None),
        })
    }

    /// Path of the cached JPEG for `path` at `secs` (5 s buckets), producing it when missing.
    /// Blocks until done. A newer request for the same file cancels older queued ones, which
    /// then return [`CoreError::Cancelled`].
    pub fn thumbnail_at(&self, path: &Path, secs: f64) -> Result<PathBuf> {
        if !secs.is_finite() || secs < 0.0 {
            return Err(CoreError::InvalidArgument(format!("invalid time: {secs}")));
        }
        if formats::is_model_file(path) {
            // A model has no timeline: one picture, whatever the time. One at an address is not
            // opened by the player either, and mpv cannot draw it.
            if address::from_path(path).is_some() {
                return Err(CoreError::Unsupported("a 3D model at an address".into()));
            }
            return self
                .request(path, path, Request::Model)?
                .ok_or_else(|| CoreError::Io("no picture produced for the model".into()));
        }
        let start = (secs as u64 / BUCKET_SECS) * BUCKET_SECS;
        let no_frame = || CoreError::Io(format!("no frame produced at {start}s"));
        let mut recording = self.recording_of(path, false);
        // A recording still being written grows: a time past the last known part looks again.
        if recording
            .as_deref()
            .is_some_and(|(run, _)| run.part_at(start as f64).is_none())
        {
            recording = self.recording_of(path, true);
        }
        let (source, local) = match recording.as_deref() {
            Some((run, _)) => run.part_at(start as f64).ok_or_else(no_frame)?,
            None => (path, start as f64),
        };
        self.request(path, source, Request::Thumbnail(local))?
            .ok_or_else(no_frame)
    }

    fn recording_of(&self, path: &Path, fresh: bool) -> Option<Arc<(split::Recording, f64)>> {
        if address::from_path(path).is_some() {
            return None;
        }
        let mut memo = lock(&self.recording);
        if !fresh
            && let Some(r) = memo.as_ref()
            && r.path == path
            && r.at.elapsed() < RECORDING_TTL
        {
            return r.found.clone();
        }
        // A file that is named like a part but belongs to no recording is remembered too, so the
        // folder is not listed again on every hover.
        let found = split::for_file(path).map(Arc::new);
        *memo = Some(ResolvedRecording {
            path: path.to_path_buf(),
            at: Instant::now(),
            found: found.clone(),
        });
        found
    }

    /// Returns a cached JPEG from an embedded cover or the path to a sibling cover image.
    /// Returns `None` for video files and for audio files without a cover. Shares the thumbnail
    /// worker and its cancellation rules.
    pub fn cover_art(&self, path: &Path) -> Result<Option<PathBuf>> {
        if formats::is_model_file(path) {
            return Ok(None);
        }
        self.request(path, path, Request::CoverArt)
    }

    fn request(&self, path: &Path, source: &Path, request: Request) -> Result<Option<PathBuf>> {
        let key = match address::from_path(source) {
            Some(url) => {
                if matches!(request, Request::CoverArt) {
                    return Ok(None);
                }
                format!("{:016x}", fnv1a64(url.as_bytes()))
            }
            None => file_key(source)?,
        };
        let name = match request {
            Request::Thumbnail(start) => {
                let version = thumbnail_version_tag(source);
                if start.fract() == 0.0 {
                    format!("{start:08.0}{version}.jpg")
                } else {
                    format!("{start:.9}{version}.jpg")
                }
            }
            Request::CoverArt => "cover.jpg".to_string(),
            Request::Model => MODEL_FILE.to_string(),
        };
        let out = self.cache_dir.join(key).join(name);
        if out.is_file() {
            return Ok(Some(out));
        }
        if matches!(request, Request::Model) {
            let partial = out.with_file_name(MODEL_PARTIAL_FILE);
            let fresh = std::fs::metadata(&partial)
                .and_then(|m| m.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < PARTIAL_TTL));
            if fresh {
                return Ok(Some(partial));
            }
        }
        let (tx, rx) = channel();
        {
            let mut q = lock(&self.inner.queue);
            if q.stop {
                return Err(CoreError::Shutdown);
            }
            q.push(Job {
                path: path.to_path_buf(),
                source: source.to_path_buf(),
                out,
                request,
                tx,
            });
        }
        self.inner.cv.notify_one();
        match rx.recv_timeout(WAIT_TIMEOUT) {
            Ok(r) => r,
            Err(_) => Err(CoreError::Io("thumbnail request timed out".into())),
        }
    }

    /// True once the headless mpv failed to start for good (a libmpv build without the image output):
    /// seek previews and covers cannot be made, so a caller can stop offering them. Pictures of 3D
    /// models do not need mpv and are not affected. False until a job has needed mpv.
    pub fn unavailable(&self) -> bool {
        self.inner.mpv_failed.load(Ordering::SeqCst)
    }

    /// Stops the worker; queued requests fail with `Cancelled`. Safe to call repeatedly.
    pub fn shutdown(&self) {
        {
            let mut q = lock(&self.inner.queue);
            q.stop = true;
            for job in q.jobs.drain(..) {
                let _ = job.tx.send(Err(CoreError::Cancelled));
            }
        }
        self.inner.cv.notify_all();
        if let Some(h) = lock(&self.thread).take() {
            let _ = h.join();
        }
    }
}

impl Drop for ThumbnailGenerator {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Cache-name suffix that keeps thumbnails made before the Insta360 crop (raw circles) from being served:
/// bump the number whenever the Insta360 filter changes. Other files keep their plain names. `.osv` files
/// (DJI) have their own number: their thumbnail used to show the back lens, and the Osmo 360 II's
/// calibration (front lens on track 0) was not read.
fn thumbnail_version_tag(path: &Path) -> &'static str {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("osv"))
    {
        "-osvv3"
    } else if insta360::is_insta360_name(path) {
        "-i360v1"
    } else if gopro::is_max_name(path) {
        "-maxv1"
    } else {
        ""
    }
}

/// The thumbnail filter of the last file asked for, with the identity (`file_key`) it was made
/// for: a file replaced in place gets a new one.
type FilterMemo = Option<(PathBuf, String, Option<String>)>;

/// The headless mpv, started by the first job that needs it.
struct Engine {
    lib: Option<Arc<MpvLib>>,
    /// The scratch folder of this generator (created with the mpv).
    work: PathBuf,
    state: EngineState,
}

enum EngineState {
    Idle,
    Ready(Mpv),
    /// The start failed: every job that needs mpv gets the same error without trying again.
    Failed(CoreError),
}

impl Engine {
    fn new(lib: Arc<MpvLib>, work: PathBuf) -> Self {
        Self {
            lib: Some(lib),
            work,
            state: EngineState::Idle,
        }
    }

    /// An engine that never starts mpv (the tests of what needs none).
    #[cfg(test)]
    fn unavailable(work: PathBuf) -> Self {
        Self {
            lib: None,
            work,
            state: EngineState::Failed(CoreError::Unsupported("no libmpv in this test".into())),
        }
    }

    /// The mpv, started now if no job needed it before. A failure other than the file system's is
    /// remembered: it would fail again, and every job gets it without a new try.
    fn mpv(&mut self) -> Result<&Mpv> {
        if matches!(self.state, EngineState::Idle) {
            match self.start() {
                Ok(mpv) => self.state = EngineState::Ready(mpv),
                // A file system hiccup (the cache folder, a full disk) is tried again by the next job.
                Err(e @ CoreError::Io(_)) => return Err(e),
                Err(e) => self.state = EngineState::Failed(e),
            }
        }
        match &self.state {
            EngineState::Ready(mpv) => Ok(mpv),
            EngineState::Failed(e) => Err(e.clone()),
            EngineState::Idle => Err(CoreError::Shutdown),
        }
    }

    fn start(&self) -> Result<Mpv> {
        let lib = self
            .lib
            .as_ref()
            .ok_or_else(|| CoreError::Unsupported("no libmpv".into()))?;
        let _ = std::fs::remove_dir_all(&self.work);
        std::fs::create_dir_all(&self.work)?;
        let opt = |k: &str, v: &str| (k.to_string(), v.to_string());
        let options = vec![
            opt("vo", "image"),
            opt("vo-image-format", "jpg"),
            opt("vo-image-jpeg-quality", &JPEG_QUALITY.to_string()),
            opt("vo-image-outdir", &self.work.to_string_lossy()),
            opt("ao", "null"),
            opt("hr-seek", "no"),
            opt("vf", "scale=320:-2"),
            opt("frames", "1"),
            opt("hwdec", "no"),
            opt("keep-open", "no"),
            opt("idle", "yes"),
            opt("terminal", "no"),
            opt("tls-verify", "yes"),
            opt("ytdl", "no"),
            opt("network-timeout", address::NETWORK_TIMEOUT_SECONDS),
            opt("config", "no"),
            opt("sub", "no"),
            opt("audio", "no"),
        ];
        let mpv = Mpv::new(Arc::clone(lib), &options).map_err(|e| match e {
            CoreError::Mpv { message, .. } if message.contains("vo") => {
                CoreError::Unsupported(format!("image video output unavailable: {message}"))
            }
            other => other,
        })?;
        mpv.hook_add(HOOK_PRELOADED, 1)?;
        Ok(mpv)
    }

    /// True once the mpv failed to start for good.
    fn failed(&self) -> bool {
        matches!(self.state, EngineState::Failed(_))
    }

    /// Closes the mpv before its folder goes.
    fn finish(self) {
        drop(self.state);
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// What the worker keeps between the jobs that make the picture of a 3D model.
struct ModelWork {
    /// The threads the loaders and the renderer use: a few, not every core, so a picture made while a
    /// video plays leaves the player its share. `None` until the first model (and if the pool cannot
    /// be made: the global rayon pool then).
    pool: Option<rayon::ThreadPool>,
    /// Cache names of the models that could not be loaded; the same file fails the same way.
    refused: HashSet<PathBuf>,
}

impl ModelWork {
    fn new() -> Self {
        Self {
            pool: None,
            refused: HashSet::new(),
        }
    }

    /// Runs `work` on the model threads.
    fn run<T: Send>(&mut self, work: impl FnOnce() -> T + Send) -> T {
        if self.pool.is_none() {
            let threads = std::thread::available_parallelism()
                .map_or(2, |n| n.get() / 2)
                .clamp(1, 4);
            self.pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|i| format!("lanterna-still-{i}"))
                .build()
                .ok();
        }
        match &self.pool {
            Some(pool) => pool.install(work),
            None => work(),
        }
    }
}

fn worker_loop(inner: &Inner, engine: &mut Engine) {
    // The Insta360 filter of the file of the last request, so scrubbing one file reads its trailer once.
    let mut filters: FilterMemo = None;
    let mut models = ModelWork::new();
    loop {
        let job = {
            let mut q = lock(&inner.queue);
            loop {
                if q.stop {
                    return;
                }
                if let Some(j) = q.jobs.pop_front() {
                    break j;
                }
                q = inner.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let result = if job.out.is_file() {
            Ok(Some(job.out.clone()))
        } else if matches!(job.request, Request::Model) {
            produce_model(inner, &mut models, &job)
        } else if lock(&inner.queue).stop {
            // Not worth starting an mpv for.
            Err(CoreError::Cancelled)
        } else {
            let work = engine.work.clone();
            let result = match engine.mpv() {
                Ok(mpv) => produce(inner, mpv, &work, &job, &mut filters),
                Err(e) => Err(e),
            };
            if engine.failed() {
                inner.mpv_failed.store(true, Ordering::SeqCst);
            }
            result
        };
        let _ = job.tx.send(result);
    }
}

/// The picture of a 3D model: load it, draw the default view on the CPU, encode a JPEG. The worker
/// does it alone, so only one model is in memory at a time, and on a few threads. A bigger file is
/// refused. The time of the request does not matter.
fn produce_model(inner: &Inner, models: &mut ModelWork, job: &Job) -> Result<Option<PathBuf>> {
    if models.refused.contains(&job.out) {
        return Err(CoreError::InvalidModel("the model cannot be drawn".into()));
    }
    let stopped = || lock(&inner.queue).stop;
    let size = std::fs::metadata(&job.source)?.len();
    if size > MAX_MODEL_BYTES {
        return Err(CoreError::Unsupported(format!(
            "the model is {} MB, more than a picture is made of",
            size >> 20
        )));
    }
    if stopped() {
        return Err(CoreError::Cancelled);
    }
    // A bug in the renderer or a loader must not take the worker (and every later picture) down.
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        models.run(|| -> Result<(Vec<u8>, bool)> {
            // A Blender file carries a picture of itself: it is the thumbnail, and Blender never starts.
            if model3d::is_blend_path(&job.source)
                && let Some(jpeg) = blend_preview_jpeg(&job.source)
            {
                return Ok((jpeg, false));
            }
            let scene = model3d::load(&job.source)?;
            if stopped() {
                return Err(CoreError::Cancelled);
            }
            let partial = scene
                .warnings
                .iter()
                .any(|w| matches!(w, model3d::Warning::MissingFile(_)));
            let image = model3d::render_still(&scene, MODEL_WIDTH, MODEL_HEIGHT);
            drop(scene);
            let jpeg = image
                .encode_jpeg(JPEG_QUALITY)
                .map_err(|e| CoreError::Io(format!("cannot encode the picture: {e}")))?;
            Ok((jpeg, partial))
        })
    }))
    .unwrap_or_else(|_| {
        Err(CoreError::InvalidModel(
            "the picture could not be drawn".into(),
        ))
    });
    let (jpeg, partial) = match made {
        Ok(made) => made,
        Err(e) => {
            if matches!(
                e,
                CoreError::InvalidModel(_) | CoreError::UnsupportedModel { .. }
            ) {
                if models.refused.len() >= MAX_REFUSED_MODELS {
                    models.refused.clear();
                }
                models.refused.insert(job.out.clone());
            }
            return Err(e);
        }
    };
    if stopped() {
        return Err(CoreError::Cancelled);
    }
    let dir = job
        .out
        .parent()
        .ok_or_else(|| CoreError::Io("no cache folder".into()))?;
    std::fs::create_dir_all(dir)?;
    let out = if partial {
        job.out.with_file_name(MODEL_PARTIAL_FILE)
    } else {
        job.out.clone()
    };
    // Written beside its name and renamed, so a reader never sees half a file.
    let temp = dir.join(format!(
        ".model-{}-{}.tmp",
        std::process::id(),
        INSTANCE.fetch_add(1, Ordering::SeqCst)
    ));
    if let Err(e) = std::fs::write(&temp, &jpeg).and_then(|()| std::fs::rename(&temp, &out)) {
        let _ = std::fs::remove_file(&temp);
        return Err(e.into());
    }
    Ok(Some(out))
}

/// The picture saved in a Blender file, centred on the background of the pictures of models, as a JPEG.
/// `None` when the file has none.
fn blend_preview_jpeg(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    let preview = model3d::blend::preview(&bytes)?;
    drop(bytes);
    let (pw, ph) = (preview.width as usize, preview.height as usize);
    if pw == 0 || ph == 0 || preview.rgba.len() < pw * ph * 4 {
        return None;
    }
    let (w, h) = (MODEL_WIDTH as usize, MODEL_HEIGHT as usize);
    let back = model3d::BACKGROUND.map(|c| (c * 255.0).round() as u8);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for _ in 0..w * h {
        rgb.extend_from_slice(&back);
    }
    // The picture is scaled to fit the frame (never up past twice its size), the nearest pixel at a time.
    let scale = (w as f64 / pw as f64).min(h as f64 / ph as f64).min(2.0);
    let (dw, dh) = (
        ((pw as f64 * scale).round() as usize).clamp(1, w),
        ((ph as f64 * scale).round() as usize).clamp(1, h),
    );
    let (left, top) = ((w - dw) / 2, (h - dh) / 2);
    for y in 0..dh {
        let sy = (y * ph / dh).min(ph - 1);
        for x in 0..dw {
            let sx = (x * pw / dw).min(pw - 1);
            let src = &preview.rgba[(sy * pw + sx) * 4..][..4];
            let alpha = u32::from(src[3]);
            let dst = &mut rgb[((top + y) * w + left + x) * 3..][..3];
            for c in 0..3 {
                dst[c] =
                    ((u32::from(src[c]) * alpha + u32::from(dst[c]) * (255 - alpha)) / 255) as u8;
            }
        }
    }
    let image = model3d::StillImage {
        width: MODEL_WIDTH,
        height: MODEL_HEIGHT,
        rgb,
    };
    image.encode_jpeg(JPEG_QUALITY).ok()
}

fn produce(
    inner: &Inner,
    mpv: &Mpv,
    work: &Path,
    job: &Job,
    filters: &mut FilterMemo,
) -> Result<Option<PathBuf>> {
    if job.out.is_file() {
        return Ok(Some(job.out.clone()));
    }
    clear_frames(work);
    let path = job
        .source
        .to_str()
        .ok_or_else(|| CoreError::InvalidArgument("path is not valid UTF-8".into()))?;
    let remote = address::from_path(&job.source);
    let target = remote.map_or_else(|| path.into(), address::mpv_address);
    let options = match job.request {
        Request::Thumbnail(start) if remote.is_some() => {
            // A thumbnail job owns one source. Playlist expansion can leave events for a
            // different entry queued when the next job starts.
            format!(
                "start={start},access-references=no,{}",
                address::load_options()
            )
        }
        Request::Thumbnail(start) => match cached_filter(filters, &job.source) {
            Some(filter) => format!("start={start},{filter}"),
            None => format!("start={start}"),
        },
        // mpv keeps still images on screen after rendering the frame unless their duration is set.
        Request::CoverArt => cover_options(remote.is_some()),
        Request::Model => return Err(CoreError::InvalidArgument("not an mpv job".into())),
    };
    mpv.command(&["loadfile", &target, "replace", "-1", &options])?;
    let began = Instant::now();
    let mut started = false;
    let mut cover = None;
    loop {
        match mpv.wait_event(Duration::from_millis(100)) {
            MpvEvent::StartFile => started = true,
            MpvEvent::Hook { id, .. } => {
                if started
                    && remote.is_some()
                    && !address::preview_allowed(
                        mpv,
                        mpv.get_property_f64("duration").unwrap_or_default(),
                    )
                {
                    mpv.hook_continue(id)?;
                    stop_and_drain(mpv);
                    return Ok(None);
                }
                if started && matches!(job.request, Request::CoverArt) {
                    cover = Some(select_cover(mpv));
                }
                mpv.hook_continue(id)?;
            }
            MpvEvent::EndFile { reason, error } if started => {
                // In both cases with no cover to decode, mpv ends with all tracks disabled.
                match cover.transpose()? {
                    Some(CoverSource::Video) => return Ok(None),
                    Some(CoverSource::Folder) => return Ok(folder_cover(&job.path)),
                    Some(CoverSource::Embedded) => {}
                    None if reason == EndFileReason::Error => {
                        return Err(CoreError::Io(format!(
                            "cannot decode file: {}",
                            error.unwrap_or_default()
                        )));
                    }
                    None => {}
                }
                break;
            }
            MpvEvent::Shutdown => return Err(CoreError::Shutdown),
            _ => {}
        }
        if lock(&inner.queue).stop {
            stop_and_drain(mpv);
            return Err(CoreError::Cancelled);
        }
        if began.elapsed() > JOB_TIMEOUT {
            stop_and_drain(mpv);
            return Err(CoreError::Io("thumbnail generation timed out".into()));
        }
    }
    let Some(frame) = find_frame(work) else {
        return match job.request {
            Request::Thumbnail(_) => Ok(None),
            Request::CoverArt => Ok(folder_cover(&job.path)),
            Request::Model => Ok(None),
        };
    };
    if let Some(dir) = job.out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::rename(&frame, &job.out)?;
    Ok(Some(job.out.clone()))
}

/// Load options of a cover job. A remote source gets the restricted protocol set and no playlist
/// references, so an address can never make this instance read a local file or another host.
fn cover_options(remote: bool) -> String {
    let base = "vid=no,cover-art-auto=no,audio-display=embedded-first,image-display-duration=0.1";
    if remote {
        format!("{base},access-references=no,{}", address::load_options())
    } else {
        base.to_string()
    }
}

/// Fraction of a lens circle's diameter that a thumbnail shows (the middle, where distortion is lowest).
const FISHEYE_CROP: f64 = 0.6;

fn cached_filter(cache: &mut FilterMemo, path: &Path) -> Option<String> {
    let key = file_key(path).unwrap_or_default();
    if let Some((cached, cached_key, filter)) = cache
        && cached == path
        && *cached_key == key
    {
        return filter.clone();
    }
    let filter = insta360_filter(path).or_else(|| gopro_filter(path));
    *cache = Some((path.to_path_buf(), key, filter.clone()));
    filter
}

/// The file-local mpv options of a thumbnail of an Insta360 file: a `vf` with a 16:9 piece from the middle
/// of the front lens's circle (lens 1, the left half of an LRV preview), turned upright. For a file with
/// a track per lens the front lens is the one whose yaw is nearest 0, which is lens 1 for Insta360 and
/// the second track for the DJI Osmo 360 (the first for the Osmo 360 II, whose master lens is on track 0):
/// then `vid` selects that track too. `None` for other files and
/// for anything unreadable, which then keep the default `scale` only.
fn insta360_filter(path: &Path) -> Option<String> {
    if !insta360::is_insta360_name(path) {
        return None;
    }
    let info = insta360::inspect(path)?;
    let track = info.video_tracks.first()?;
    let lenses = match info.trailer {
        Some(TrailerInfo {
            model,
            calibration: Some(cal),
            ..
        }) => DualFisheye::from_calibration(model.as_deref(), &cal),
        _ => dji::read_calibration(path).map_or_else(
            || DualFisheye::nominal(200.0),
            |c| DualFisheye::from_dji(&c),
        ),
    };
    // A `_10_` file shows lens 2 on its own; a file with a track per lens shows the front lens; everything
    // else starts with lens 1.
    let lens = match info.layout {
        Layout::PairOfFiles { .. } => usize::from(insta360::is_second_lens_file(path)),
        Layout::TwoTracks => front_lens(&lenses),
        Layout::SideBySide => 0,
    };
    let one_lens = info.layout != Layout::SideBySide;
    let vf = fisheye_crop_filter(
        &lenses.lenses[lens],
        lens == 1,
        one_lens,
        track.width,
        track.height,
    )?;
    let vid = if info.layout == Layout::TwoTracks && lens == 1 {
        "vid=2,"
    } else {
        ""
    };
    Some(format!("{vid}vf={}", mpv_quote(&vf)))
}

/// The file-local options of a thumbnail of a GoPro MAX file: a 16:9 piece from the middle of the front
/// face, the centre of the first video track (the only one played). `None` for other files.
fn gopro_filter(path: &Path) -> Option<String> {
    let layout = gopro::inspect(path)?.layout;
    let (w, h) = (layout.width(), layout.height);
    let (cw, ch) = (960, 540);
    let vf = format!(
        "crop={cw}:{ch}:{}:{},scale=320:-2",
        (w - cw) / 2,
        (h - ch) / 2
    );
    Some(format!("vid=1,vf={}", mpv_quote(&vf)))
}

/// The lens that looks forward: the one whose yaw is nearest 0 (the first on a tie).
fn front_lens(lenses: &DualFisheye) -> usize {
    let off = |l: &FisheyeLens| (l.yaw + 180.0).rem_euclid(360.0) - 180.0;
    usize::from(off(&lenses.lenses[1]).abs() < off(&lenses.lenses[0]).abs())
}

/// The crop, turn and scale for the circle of `lens` in a `frame_w` x `frame_h` picture. The lens centre
/// is normalised over a side-by-side frame, so for a picture holding one lens (`one_lens`: a pair file or
/// a track) it is mapped back to that lens's own half first. The picture is turned by the multiple of 90
/// degrees nearest to the lens roll (the only turns that keep it a plain crop).
fn fisheye_crop_filter(
    lens: &FisheyeLens,
    second: bool,
    one_lens: bool,
    frame_w: u32,
    frame_h: u32,
) -> Option<String> {
    let (fw, fh) = (f64::from(frame_w), f64::from(frame_h));
    let u = if one_lens {
        (lens.u - if second { 0.5 } else { 0.0 }) * 2.0
    } else {
        lens.u
    };
    let (cx, cy, r) = (u * fw, lens.v * fh, lens.radius * fh);
    if !(cx.is_finite() && cy.is_finite() && r.is_finite()) || r < 8.0 {
        return None;
    }
    let turns = ((lens.roll / 90.0).round() as i32).rem_euclid(4);
    // A multiple of 32 wide, so the 16:9 height is a whole even number.
    let out_w = ((FISHEYE_CROP * 2.0 * r) / 32.0).floor().max(1.0) * 32.0;
    let out_h = out_w / 16.0 * 9.0;
    // The crop is made before the turn, so a quarter turn swaps its sides.
    let (w, h) = if turns % 2 == 1 {
        (out_h, out_w)
    } else {
        (out_w, out_h)
    };
    let (w, h) = (w.min(fw), h.min(fh));
    let x = ((cx - w / 2.0).round()).clamp(0.0, fw - w);
    let y = ((cy - h / 2.0).round()).clamp(0.0, fh - h);
    let turn = match turns {
        1 => ",transpose=1",
        2 => ",hflip,vflip",
        3 => ",transpose=2",
        _ => "",
    };
    Some(format!("crop={w}:{h}:{x}:{y}{turn},scale=320:-2"))
}

enum CoverSource {
    Video,
    Folder,
    Embedded,
}

fn select_cover(mpv: &Mpv) -> Result<CoverSource> {
    let tracks = parse_tracks(&mpv.get_property_node("track-list")?);
    if MediaProfile::for_kind(media_kind_from_tracks(&tracks, None)).artwork != Artwork::Cover {
        return Ok(CoverSource::Video);
    }
    if let Some(track) = tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.albumart && !t.external)
    {
        mpv.set_property_string("file-local-options/vid", &track.id.to_string())?;
        return Ok(CoverSource::Embedded);
    }
    Ok(CoverSource::Folder)
}

fn folder_cover(path: &Path) -> Option<PathBuf> {
    let stems = ["cover", "folder", "front", "albumart"];
    let extensions = ["jpg", "jpeg", "png"];
    std::fs::read_dir(folder(path))
        .ok()?
        .filter_map(|entry| {
            let candidate = entry.ok()?.path();
            let stem = candidate.file_stem()?.to_str()?;
            let extension = candidate.extension()?.to_str()?;
            let priority = stems
                .iter()
                .position(|name| stem.eq_ignore_ascii_case(name))?;
            (extensions
                .iter()
                .any(|name| extension.eq_ignore_ascii_case(name))
                && candidate.is_file())
            .then_some((priority, candidate))
        })
        .min()
        .map(|(_, path)| path)
}

/// Stops the current file and waits (up to 2 s) for its `EndFile`, so a late end-of-file
/// event or frame of the abandoned file cannot leak into the next job.
fn stop_and_drain(mpv: &Mpv) {
    let _ = mpv.command(&["stop"]);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(2) {
        match mpv.wait_event(Duration::from_millis(100)) {
            MpvEvent::EndFile { .. } | MpvEvent::Shutdown => break,
            _ => {}
        }
    }
}

/// Removes leftover frames from the work directory before a job.
fn clear_frames(work: &Path) {
    if let Ok(entries) = std::fs::read_dir(work) {
        for entry in entries.flatten() {
            if is_jpeg(&entry.path()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// The frame `vo=image` wrote for the current job. Its file name is not fixed: some mpv
/// versions (0.41) keep counting across files in one instance (`00000002.jpg` for the
/// second job), others restart at `00000001.jpg`. The directory is cleared before each job,
/// so normally one JPEG is present; if several are, the highest-numbered (newest) wins.
fn find_frame(work: &Path) -> Option<PathBuf> {
    std::fs::read_dir(work)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_jpeg(p) && p.is_file())
        .max_by(|a, b| a.file_name().cmp(&b.file_name()))
}

fn is_jpeg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg"))
}

#[cfg(test)]
mod tests;
