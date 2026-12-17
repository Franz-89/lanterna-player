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
    stop: bool,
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
        lock(&self.shared.slot).latest.put(request);
        self.shared.cv.notify_one();
    }

    /// Forgets pending work and the result of any request in flight.
    pub fn cancel(&self) {
        lock(&self.shared.slot).latest.cancel();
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
        let (generation, request) = {
            let mut s = lock(&shared.slot);
            loop {
                if s.stop {
                    drop(s);
                    if let Some(g) = generator.take() {
                        g.shutdown();
                    }
                    return;
                }
                if let Some(job) = s.latest.take() {
                    break job;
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
        if request.cover {
            let image = g
                .cover_art(&request.path)
                .map_err(|e| e.to_string())
                .and_then(|found| found.map(|p| decode_cover(&p)).transpose());
            if lock(&shared.slot).latest.is_current(generation) {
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
const COVER_MAX_SIDE: usize = 1024;

/// Decodes a cover off the main thread, cut to its central square.
fn decode_cover(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, bgra) = decode(path)?;
    let (side, square) = square_cover(&bgra, w as usize, h as usize, COVER_MAX_SIDE);
    Ok((side as u32, side as u32, square))
}

/// The central square of premultiplied BGRA rows (`w * 4` bytes each), shrunk to at most `max`
/// pixels a side by averaging blocks of pixels. Returns the side and the pixels.
fn square_cover(bgra: &[u8], w: usize, h: usize, max: usize) -> (usize, Vec<u8>) {
    let side = w.min(h);
    if side == 0 {
        return (0, Vec::new());
    }
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    let out_side = side.min(max.max(1));
    let mut out = vec![0u8; out_side * out_side * 4];
    for oy in 0..out_side {
        let (ya, yb) = (
            oy * side / out_side,
            ((oy + 1) * side / out_side).max(oy * side / out_side + 1),
        );
        for ox in 0..out_side {
            let (xa, xb) = (
                ox * side / out_side,
                ((ox + 1) * side / out_side).max(ox * side / out_side + 1),
            );
            let mut sum = [0u32; 4];
            for y in ya..yb {
                let row = ((y0 + y) * w + x0) * 4;
                for x in xa..xb {
                    for (c, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(bgra[row + x * 4 + c]);
                    }
                }
            }
            let count = ((yb - ya) * (xb - xa)) as u32;
            let at = (oy * out_side + ox) * 4;
            for (c, total) in sum.iter().enumerate() {
                out[at + c] = (total / count) as u8;
            }
        }
    }
    (out_side, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_cover_is_cut_to_its_central_square() {
        // 4 x 2 pixels, each pixel's blue channel is its column.
        let mut px = Vec::new();
        for _row in 0..2 {
            for col in 0..4u8 {
                px.extend_from_slice(&[col, 0, 0, 255]);
            }
        }
        let (side, out) = square_cover(&px, 4, 2, 1024);
        assert_eq!(side, 2);
        // Columns 1 and 2 remain.
        assert_eq!([out[0], out[4]], [1, 2]);
        assert_eq!(out.len(), 2 * 2 * 4);
    }

    #[test]
    fn a_big_cover_is_shrunk_to_the_limit_by_averaging() {
        // 4 x 4 pixels: left half 0, right half 200; shrunk to 2 x 2 keeps the halves.
        let mut px = Vec::new();
        for _row in 0..4 {
            for col in 0..4 {
                let v = if col < 2 { 0 } else { 200 };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let (side, out) = square_cover(&px, 4, 4, 2);
        assert_eq!(side, 2);
        assert_eq!([out[0], out[4]], [0, 200]);
        assert_eq!(out[3], 255);
        assert_eq!(square_cover(&[], 0, 0, 2).0, 0);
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
