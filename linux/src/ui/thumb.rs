//! Seek-preview thumbnails: a worker thread owns the core `ThumbnailGenerator` (a second, headless
//! mpv that writes small JPEGs), decodes the JPEG it produces and hands raw pixels to the main
//! loop. Mirrors windows/src/ui/thumb.rs.
//!
//! Only the newest request matters: a request replaces the pending one, and results of requests
//! made obsolete by [`ThumbWorker::cancel`] are dropped instead of being posted. The generator
//! (and with it the second mpv) is created on the first request, so a session that never hovers
//! the seek bar never pays for it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use gtk::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::ThumbnailGenerator;
use lanterna_core::mpv::MpvLib;

/// Seconds covered by one thumbnail; the core caches one JPEG per bucket.
pub const BUCKET_SECS: u64 = 5;

/// Thumbnails kept as textures (about 230 KB each).
const CACHE_SIZE: usize = 48;

pub fn bucket_of(secs: f64) -> u64 {
    if secs.is_finite() && secs > 0.0 {
        secs as u64 / BUCKET_SECS
    } else {
        0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThumbRequest {
    pub path: PathBuf,
    pub bucket: u64,
    /// The cover of an audio file instead of a frame (the bucket is then unused).
    pub cover: bool,
}

/// A decoded preview: premultiplied BGRA rows of `width * 4` bytes.
pub struct ThumbImage {
    pub path: PathBuf,
    pub bucket: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl ThumbImage {
    /// The picture as a texture (main thread; cheap, the pixels are already decoded).
    pub fn texture(&self) -> gdk::Texture {
        let bytes = glib::Bytes::from(&self.bgra[..]);
        gdk::MemoryTexture::new(
            self.width as i32,
            self.height as i32,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &bytes,
            self.width as usize * 4,
        )
        .upcast()
    }
}

// ---------------------------------------------------------------------------------------------
// Latest-wins slot

/// One pending request, replaced by every newer one. A generation number lets the worker tell,
/// after a slow job, whether the world was reset (file changed, tooltip hidden) while it worked.
pub struct Latest<T> {
    pending: Option<(u64, T)>,
    generation: u64,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Latest {
            pending: None,
            generation: 0,
        }
    }
}

impl<T> Latest<T> {
    pub fn put(&mut self, request: T) {
        self.pending = Some((self.generation, request));
    }

    pub fn take(&mut self) -> Option<(u64, T)> {
        self.pending.take()
    }

    /// Forgets the pending request and makes every job in flight obsolete.
    pub fn cancel(&mut self) {
        self.generation += 1;
        self.pending = None;
    }

    /// Nothing is waiting: a job that ended in an error was not superseded by a newer one.
    pub fn is_idle(&self) -> bool {
        self.pending.is_none()
    }

    pub fn is_current(&self, generation: u64) -> bool {
        generation == self.generation
    }
}

// ---------------------------------------------------------------------------------------------
// Texture cache

/// A small least-recently-used cache of thumbnails by bucket.
pub struct ThumbCache<V> {
    items: VecDeque<(u64, V)>,
    capacity: usize,
}

impl<V: Clone> ThumbCache<V> {
    pub fn new(capacity: usize) -> Self {
        ThumbCache {
            items: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    pub fn get(&mut self, bucket: u64) -> Option<V> {
        let i = self.items.iter().position(|(b, _)| *b == bucket)?;
        let item = self.items.remove(i)?;
        let value = item.1.clone();
        self.items.push_back(item);
        Some(value)
    }

    pub fn insert(&mut self, bucket: u64, value: V) {
        self.items.retain(|(b, _)| *b != bucket);
        self.items.push_back((bucket, value));
        while self.items.len() > self.capacity {
            self.items.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }
}

impl ThumbCache<gdk::Texture> {
    pub fn textures() -> Self {
        ThumbCache::new(CACHE_SIZE)
    }
}

// ---------------------------------------------------------------------------------------------
// Worker

/// What the worker reports to the main loop.
pub enum ThumbResult {
    Ready(ThumbImage),
    /// The picture of this bucket could not be made.
    Failed {
        path: PathBuf,
        bucket: u64,
    },
    /// The cover of an audio file, cut square; `None` when the file has no cover.
    Cover {
        path: PathBuf,
        image: Option<ThumbImage>,
    },
    /// The picture of a row of Continue watching: the frame of `position` (seconds), or the cover
    /// of an audio file.
    Recent {
        path: PathBuf,
        position: f64,
        image: ThumbImage,
    },
}

type Handler = Rc<dyn Fn(ThumbResult)>;

thread_local! {
    /// Receiver of finished thumbnails (main thread).
    static SINK: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// Sets the main-thread handler that receives finished thumbnails.
pub fn set_sink(handler: impl Fn(ThumbResult) + 'static) {
    SINK.with(|s| *s.borrow_mut() = Some(Rc::new(handler)));
}

fn deliver(image: ThumbResult) {
    glib::MainContext::default().invoke(move || {
        if let Some(handler) = SINK.with(|s| s.borrow().clone()) {
            handler(image);
        }
    });
}

struct Shared {
    slot: Mutex<Slot>,
    cv: Condvar,
    failed: AtomicBool,
    /// The core generator once created, so `Drop` can stop it while a request is waiting on it.
    generator: Mutex<Option<Arc<ThumbnailGenerator>>>,
}

#[derive(Default)]
struct Slot {
    latest: Latest<ThumbRequest>,
    /// Cover requests have a slot of their own: leaving the seek bar cancels previews, never a
    /// cover that is still being fetched.
    cover: Latest<ThumbRequest>,
    /// The rows of Continue watching, as `(file, position)`: produced one after the other.
    recent: Latest<Vec<(PathBuf, f64)>>,
    stop: bool,
}

/// What the worker takes next.
enum Job {
    Preview(u64, ThumbRequest),
    Recent(u64, Vec<(PathBuf, f64)>),
}

fn lock(m: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct ThumbWorker {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ThumbWorker {
    /// Starts the thread; it does nothing (not even loading libmpv) until the first request.
    pub fn spawn(libmpv: PathBuf, cache_dir: PathBuf) -> ThumbWorker {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot::default()),
            cv: Condvar::new(),
            failed: AtomicBool::new(false),
            generator: Mutex::new(None),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("lanterna-preview".into())
            .spawn(move || run(&worker, &libmpv, &cache_dir))
            .map_err(|e| {
                eprintln!("lanterna: cannot start the thumbnail thread: {e}");
                shared.failed.store(true, Ordering::SeqCst);
            })
            .ok();
        ThumbWorker { shared, thread }
    }

    /// True once the generator could not be created.
    pub fn unavailable(&self) -> bool {
        self.shared.failed.load(Ordering::SeqCst)
    }

    pub fn request(&self, request: ThumbRequest) {
        let mut slot = lock(&self.shared.slot);
        if request.cover {
            slot.cover.put(request);
        } else {
            slot.latest.put(request);
        }
        drop(slot);
        self.shared.cv.notify_one();
    }

    /// Forgets pending previews and the result of any preview in flight (not a cover).
    pub fn cancel(&self) {
        lock(&self.shared.slot).latest.cancel();
    }

    /// Forgets the pending cover and the result of one in flight.
    pub fn cancel_cover(&self) {
        lock(&self.shared.slot).cover.cancel();
    }

    /// Asks for the pictures of the rows of Continue watching, replacing an earlier list.
    pub fn request_recent(&self, files: Vec<(PathBuf, f64)>) {
        lock(&self.shared.slot).recent.put(files);
        self.shared.cv.notify_one();
    }

    /// Forgets the rows not produced yet and the one in flight.
    pub fn cancel_recent(&self) {
        lock(&self.shared.slot).recent.cancel();
    }
}

impl Drop for ThumbWorker {
    /// Stops the generator (queued requests return Cancelled) and waits for the thread, so libmpv
    /// is never torn down while the second mpv is still rendering.
    fn drop(&mut self) {
        {
            let mut slot = lock(&self.shared.slot);
            slot.stop = true;
            slot.latest.cancel();
            slot.cover.cancel();
            slot.recent.cancel();
        }
        self.shared.cv.notify_all();
        let generator = self
            .shared
            .generator
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(g) = generator {
            g.shutdown();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared, libmpv: &Path, cache_dir: &Path) {
    let mut generator: Option<Arc<ThumbnailGenerator>> = None;
    loop {
        let job = {
            let mut s = lock(&shared.slot);
            loop {
                if s.stop {
                    drop(s);
                    if let Some(g) = generator.take() {
                        g.shutdown();
                    }
                    return;
                }
                if let Some((generation, request)) = s.cover.take() {
                    break Job::Preview(generation, request);
                }
                if let Some((generation, request)) = s.latest.take() {
                    break Job::Preview(generation, request);
                }
                if let Some((generation, files)) = s.recent.take() {
                    break Job::Recent(generation, files);
                }
                s = shared.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        if generator.is_none() {
            generator = MpvLib::load(libmpv)
                .and_then(|lib| ThumbnailGenerator::new(lib, cache_dir))
                .map(Arc::new)
                .map_err(|e| eprintln!("lanterna: thumbnails unavailable: {e}"))
                .ok();
            if generator.is_none() {
                shared.failed.store(true, Ordering::SeqCst);
                continue;
            }
            *shared.generator.lock().unwrap_or_else(|e| e.into_inner()) = generator.clone();
        }
        let Some(g) = generator.as_ref() else {
            continue;
        };
        let (generation, request) = match job {
            Job::Preview(generation, request) => (generation, request),
            Job::Recent(generation, files) => {
                for (path, position) in files {
                    // One file at a time, so a cancelled list stops after the frame in progress.
                    let live = {
                        let slot = lock(&shared.slot);
                        !slot.stop && slot.recent.is_current(generation)
                    };
                    if !live {
                        break;
                    }
                    let audio = lanterna_core::formats::kind_of_path(&path)
                        == Some(lanterna_core::MediaKind::Audio);
                    let produced = if audio {
                        g.cover_art(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|found| {
                                found.map_or(Err("no cover".to_owned()), |p| decode_cover(&p))
                            })
                    } else {
                        g.thumbnail_at(&path, position)
                            .map_err(|e| e.to_string())
                            .and_then(|p| decode(&p))
                    };
                    match produced {
                        Ok((width, height, bgra)) => {
                            if lock(&shared.slot).recent.is_current(generation) {
                                deliver(ThumbResult::Recent {
                                    path: path.clone(),
                                    position,
                                    image: ThumbImage {
                                        path,
                                        bucket: 0,
                                        width,
                                        height,
                                        bgra,
                                    },
                                });
                            }
                        }
                        Err(e) => eprintln!("lanterna: recent thumbnail failed: {e}"),
                    }
                }
                continue;
            }
        };
        if request.cover {
            let image = g
                .cover_art(&request.path)
                .map_err(|e| e.to_string())
                .and_then(|found| found.map(|p| decode_cover(&p)).transpose());
            if lock(&shared.slot).cover.is_current(generation) {
                if let Err(e) = &image {
                    eprintln!("lanterna: cover unavailable: {e}");
                }
                deliver(ThumbResult::Cover {
                    path: request.path,
                    image: image
                        .ok()
                        .flatten()
                        .map(|(width, height, bgra)| ThumbImage {
                            path: PathBuf::new(),
                            bucket: 0,
                            width,
                            height,
                            bgra,
                        }),
                });
            }
            continue;
        }
        let secs = (request.bucket * BUCKET_SECS) as f64;
        let produced = g
            .thumbnail_at(&request.path, secs)
            .map_err(|e| e.to_string())
            .and_then(|p| decode(&p));
        match produced {
            Ok((width, height, bgra)) => {
                if lock(&shared.slot).latest.is_current(generation) {
                    deliver(ThumbResult::Ready(ThumbImage {
                        path: request.path,
                        bucket: request.bucket,
                        width,
                        height,
                        bgra,
                    }));
                }
            }
            Err(e) => {
                // A request replaced by a newer one is not a failure; the newer one is on its way.
                let report = {
                    let s = lock(&shared.slot);
                    !s.stop && s.latest.is_current(generation) && s.latest.is_idle()
                };
                if report {
                    eprintln!("lanterna: thumbnail at {secs:.1}s failed: {e}");
                    deliver(ThumbResult::Failed {
                        path: request.path,
                        bucket: request.bucket,
                    });
                }
            }
        }
    }
}

/// Decodes a JPEG off the main thread (GDK's loader needs no display).
fn decode(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let texture = gdk::Texture::from_filename(path).map_err(|e| e.to_string())?;
    let (w, h) = (
        texture.width().max(1) as usize,
        texture.height().max(1) as usize,
    );
    let mut bgra = vec![0u8; w * 4 * h];
    texture.download(&mut bgra, w * 4);
    Ok((w as u32, h as u32, bgra))
}

/// Largest side of a cover kept for the window (a bigger one is shrunk): the cover is drawn at
/// most as big as the full-screen view needs, so more pixels only cost memory.
const COVER_MAX_SIDE: i32 = 1024;

/// Size to decode a picture of `w` x `h` at so that its shorter side is at most `max`: the loader
/// shrinks while it decodes, so a huge folder image is never held at full size.
fn cover_decode_size(w: i32, h: i32, max: i32) -> (i32, i32) {
    let short = w.min(h).max(1);
    if short <= max {
        return (w.max(1), h.max(1));
    }
    let k = f64::from(max) / f64::from(short);
    (
        ((f64::from(w) * k).round() as i32).max(1),
        ((f64::from(h) * k).round() as i32).max(1),
    )
}

/// Decodes a cover off the main thread, shrunk while decoding and cut to its central square, as
/// premultiplied BGRA.
fn decode_cover(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    use gtk::gdk_pixbuf::Pixbuf;
    let (_, w, h) = Pixbuf::file_info(path).ok_or("not a picture")?;
    let (dw, dh) = cover_decode_size(w, h, COVER_MAX_SIDE);
    let full = Pixbuf::from_file_at_scale(path, dw, dh, false).map_err(|e| e.to_string())?;
    let side = full.width().min(full.height());
    let square = full.new_subpixbuf(
        (full.width() - side) / 2,
        (full.height() - side) / 2,
        side,
        side,
    );
    Ok((side as u32, side as u32, premultiplied_bgra(&square)))
}

/// The pixels of a picture as premultiplied BGRA rows of `width * 4` bytes.
fn premultiplied_bgra(p: &gtk::gdk_pixbuf::Pixbuf) -> Vec<u8> {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let (stride, channels, alpha) = (
        p.rowstride() as usize,
        p.n_channels() as usize,
        p.has_alpha(),
    );
    let bytes = p.read_pixel_bytes();
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &bytes[y * stride..];
        for x in 0..w {
            let px = &row[x * channels..];
            let a = if alpha { u32::from(px[3]) } else { 255 };
            let mul = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
            out.extend_from_slice(&[mul(px[2]), mul(px[1]), mul(px[0]), a as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_are_decoded_at_most_1024_on_the_short_side() {
        assert_eq!(cover_decode_size(300, 300, 1024), (300, 300));
        assert_eq!(cover_decode_size(1024, 5000, 1024), (1024, 5000));
        assert_eq!(cover_decode_size(4000, 2000, 1024), (2048, 1024));
        assert_eq!(cover_decode_size(8000, 8000, 1024), (1024, 1024));
        assert_eq!(cover_decode_size(0, 0, 1024), (1, 1));
    }

    #[test]
    fn a_cover_becomes_its_central_square_in_premultiplied_bgra() {
        let dir = std::env::temp_dir().join(format!("lanterna-cover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 4 x 2 pixels: column n is (r = 10 n, g = 0, b = 200), no alpha.
        let px =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 2).unwrap();
        for x in 0..4 {
            for y in 0..2 {
                px.put_pixel(x, y, 10 * x as u8, 0, 200, 255);
            }
        }
        let path = dir.join("c.png");
        px.savev(&path, "png", &[]).unwrap();
        let (w, h, bgra) = decode_cover(&path).unwrap();
        assert_eq!((w, h), (2, 2));
        // Columns 1 and 2 remain; BGRA order, opaque.
        assert_eq!(&bgra[0..4], &[200, 0, 10, 255]);
        assert_eq!(&bgra[4..8], &[200, 0, 20, 255]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn newest_request_wins() {
        let mut l = Latest::default();
        l.put(1);
        l.put(2);
        assert_eq!(l.take(), Some((0, 2)));
        assert_eq!(l.take(), None);
    }

    #[test]
    fn cancel_drops_pending_and_obsoletes_running() {
        let mut l = Latest::default();
        l.put("a");
        let (gen_a, _) = l.take().unwrap();
        l.put("b");
        l.cancel();
        assert!(l.take().is_none());
        assert!(!l.is_current(gen_a));
        l.put("c");
        let (gen_c, _) = l.take().unwrap();
        assert!(l.is_current(gen_c));
    }

    #[test]
    fn buckets_are_five_seconds() {
        assert_eq!(bucket_of(0.0), 0);
        assert_eq!(bucket_of(4.99), 0);
        assert_eq!(bucket_of(5.0), 1);
        assert_eq!(bucket_of(-3.0), 0);
        assert_eq!(bucket_of(f64::NAN), 0);
    }

    #[test]
    fn cache_is_bounded_and_least_recently_used() {
        let mut c = ThumbCache::new(3);
        for b in 0..3 {
            c.insert(b, b * 10);
        }
        assert_eq!(c.get(0), Some(0)); // 0 is now the newest
        c.insert(3, 30); // evicts 1
        assert_eq!(c.len(), 3);
        assert_eq!(c.get(1), None);
        assert_eq!(c.get(0), Some(0));
        assert_eq!(c.get(3), Some(30));
        c.insert(3, 31);
        assert_eq!(c.len(), 3);
        assert_eq!(c.get(3), Some(31));
        c.clear();
        assert_eq!(c.len(), 0);
    }
}
