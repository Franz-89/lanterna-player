//! Textures that arrive after the first frame: a worker decodes them one after the other while the
//! renderer shows the bare mesh, and the host collects each one with [`TextureStream::poll`] on its
//! GPU thread. Platform neutral: the OpenGL and the Direct3D renderers use the same stream.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::error::ModelError;
use super::scene::Texture;
use super::texture::{DecodedTexture, decode_texture};

/// Decoded pixels that wait to be collected: past this the workers pause (one image bigger than
/// the limit still waits alone), so a host that is slow to poll does not make memory grow.
const PENDING_BYTES: usize = 256 << 20;
/// Workers decoding at once. Textures decode on cores the rest of the player is not using much
/// while a model is being looked at, but two keep the first frames fast without hogging the machine.
const WORKERS: usize = 2;

/// One texture, decoded or not.
#[derive(Debug)]
pub struct StreamedTexture {
    /// Index into `Scene::textures`.
    pub index: usize,
    pub result: Result<DecodedTexture, ModelError>,
}

struct Shared {
    queue: Mutex<Queue>,
    /// Signalled when the queue shrinks (a worker may go on) and when the stream is cancelled.
    room: Condvar,
    cancelled: AtomicBool,
    next: AtomicUsize,
}

#[derive(Default)]
struct Queue {
    items: VecDeque<StreamedTexture>,
    bytes: usize,
    /// Workers that have not finished their loop.
    running: usize,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Decodes the textures of a scene in the background. Dropping it, or [`cancel`](Self::cancel),
/// stops the workers after the image they are decoding.
pub struct TextureStream {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    total: usize,
}

impl TextureStream {
    /// Starts decoding `textures` in order. `wake` is called from a worker thread whenever a texture
    /// has been queued (and once more when the last worker is done): ask the host for a redraw there,
    /// do not touch GL.
    pub fn start(textures: &[Texture], wake: impl Fn() + Send + Sync + 'static) -> Self {
        let textures: Arc<[Texture]> = textures.into();
        let wake: Wake = Arc::new(wake);
        let count = WORKERS.min(textures.len());
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                running: count,
                ..Queue::default()
            }),
            room: Condvar::new(),
            cancelled: AtomicBool::new(false),
            next: AtomicUsize::new(0),
        });
        let workers = (0..count)
            .filter_map(|n| {
                let (shared, textures, wake) = (shared.clone(), textures.clone(), wake.clone());
                std::thread::Builder::new()
                    .name(format!("model-textures-{n}"))
                    .spawn(move || work(&shared, &textures, &*wake))
                    .ok()
            })
            .collect::<Vec<_>>();
        if workers.len() < count {
            // A thread that could not start never decrements `running`: take it off here.
            let mut q = lock(&shared.queue);
            q.running -= count - workers.len();
        }
        Self {
            shared,
            workers,
            total: textures.len(),
        }
    }

    /// The next texture that is ready, in the order they finished. `None` when nothing is ready now.
    pub fn poll(&self) -> Option<StreamedTexture> {
        let mut q = lock(&self.shared.queue);
        let item = q.items.pop_front()?;
        q.bytes = q.bytes.saturating_sub(pixel_bytes(&item));
        drop(q);
        self.shared.room.notify_all();
        Some(item)
    }

    /// True when every texture has been collected or failed and no worker is left.
    pub fn is_done(&self) -> bool {
        let q = lock(&self.shared.queue);
        q.running == 0 && q.items.is_empty()
    }

    /// How many textures the stream was given.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Stops the workers (the one that is decoding finishes its image first) and drops what is queued.
    pub fn cancel(&self) {
        self.shared.cancelled.store(true, Ordering::Release);
        let mut q = lock(&self.shared.queue);
        q.items.clear();
        q.bytes = 0;
        drop(q);
        self.shared.room.notify_all();
    }
}

impl Drop for TextureStream {
    fn drop(&mut self) {
        self.cancel();
        // The workers are not joined: one may be inside a decode that takes a while, and the app
        // must not wait for it when a model closes. They own everything they touch.
        self.workers.clear();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn pixel_bytes(item: &StreamedTexture) -> usize {
    item.result.as_ref().map_or(0, |t| t.rgba.len())
}

fn work(shared: &Shared, textures: &[Texture], wake: &(dyn Fn() + Send + Sync)) {
    while !shared.cancelled.load(Ordering::Acquire) {
        let index = shared.next.fetch_add(1, Ordering::Relaxed);
        let Some(texture) = textures.get(index) else {
            break;
        };
        // A panic in a decoder must not take the thread (and the `running` count) with it.
        let result = std::panic::catch_unwind(|| decode_texture(&texture.source))
            .unwrap_or_else(|_| Err(ModelError::Malformed("the texture decoder failed".into())));
        let item = StreamedTexture { index, result };
        let bytes = pixel_bytes(&item);
        let mut q = lock(&shared.queue);
        // Wait for room, unless nothing is queued (an image bigger than the limit goes alone).
        while !shared.cancelled.load(Ordering::Acquire)
            && !q.items.is_empty()
            && q.bytes + bytes > PENDING_BYTES
        {
            q = shared
                .room
                .wait_timeout(q, Duration::from_millis(200))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        if shared.cancelled.load(Ordering::Acquire) {
            break;
        }
        q.bytes += bytes;
        q.items.push_back(item);
        drop(q);
        wake();
    }
    let mut q = lock(&shared.queue);
    q.running -= 1;
    let last = q.running == 0;
    drop(q);
    if last && !shared.cancelled.load(Ordering::Acquire) {
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{TextureSource, Wrap};
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![200u8; (width * height * 4) as usize])
                .unwrap();
        }
        out
    }

    fn texture(bytes: Vec<u8>) -> Texture {
        Texture {
            source: TextureSource::Embedded {
                bytes: bytes.into(),
                mime: None,
            },
            wrap_s: Wrap::Repeat,
            wrap_t: Wrap::Repeat,
        }
    }

    fn collect(stream: &TextureStream, count: usize) -> Vec<StreamedTexture> {
        let start = Instant::now();
        let mut got = Vec::new();
        while got.len() < count && start.elapsed() < Duration::from_secs(10) {
            match stream.poll() {
                Some(item) => got.push(item),
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        got
    }

    #[test]
    fn every_texture_arrives_once_and_the_host_is_woken() {
        let textures: Vec<_> = (1..=5).map(|n| texture(png(n * 4, n * 2))).collect();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let stream = TextureStream::start(&textures, move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        let mut got = collect(&stream, 5);
        got.sort_by_key(|t| t.index);
        assert_eq!(
            got.iter().map(|t| t.index).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4]
        );
        let sizes: Vec<_> = got
            .iter()
            .map(|t| t.result.as_ref().unwrap().width)
            .collect();
        assert_eq!(sizes, [4, 8, 12, 16, 20]);
        let start = Instant::now();
        while !stream.is_done() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(stream.is_done());
        assert!(wakes.load(Ordering::Relaxed) >= 5);
    }

    #[test]
    fn a_bad_texture_is_an_error_and_the_rest_still_arrive() {
        let textures = vec![
            texture(png(4, 4)),
            texture(b"not an image".to_vec()),
            texture(png(8, 8)),
        ];
        let stream = TextureStream::start(&textures, || {});
        let got = collect(&stream, 3);
        assert_eq!(got.len(), 3);
        assert!(got.iter().find(|t| t.index == 1).unwrap().result.is_err());
        assert!(got.iter().find(|t| t.index == 2).unwrap().result.is_ok());
    }

    #[test]
    fn cancelling_stops_the_workers_and_drops_what_is_queued() {
        let textures: Vec<_> = (0..40).map(|_| texture(png(64, 64))).collect();
        let stream = TextureStream::start(&textures, || {});
        stream.cancel();
        let start = Instant::now();
        while !stream.is_done() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(stream.is_done());
        assert!(stream.poll().is_none());
    }

    #[test]
    fn an_empty_scene_has_nothing_to_wait_for() {
        let stream = TextureStream::start(&[], || {});
        assert!(stream.is_done());
        assert!(stream.poll().is_none());
        assert_eq!(stream.total(), 0);
    }
}
