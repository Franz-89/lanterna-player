//! Textures that arrive after the first frame: workers decode them one after the other while the
//! renderer shows the bare mesh, and the host collects each one with [`TextureStream::poll`] on its
//! GPU thread. Platform neutral: the OpenGL and the Direct3D renderers use the same stream.
//!
//! Only the textures the active layers need are decoded (colour first, then relief, metal and
//! shadows, glow): a layer that is off when the file opens costs neither decoding nor GPU memory,
//! and [`TextureStream::set_layers`] queues what a layer turned on is missing.

use super::error::ModelError;
use super::layers::ModelLayers;
use super::scene::{Scene, Texture, TextureNeed};
use super::texture::{DecodedTexture, decode_scene_texture};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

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
    /// Signalled (with `notify_all`, after the change made under the queue lock) when the queue
    /// shrinks (a worker may go on), when work is queued and when the stream is cancelled.
    room: Condvar,
    cancelled: AtomicBool,
    /// Held while `wake` runs; `cancel` takes it, so no `wake` is running or can start once
    /// `cancel` has returned.
    wake_gate: Mutex<()>,
}

#[derive(Default)]
struct Queue {
    /// Decoded, waiting for `poll`.
    items: VecDeque<StreamedTexture>,
    bytes: usize,
    /// Texture indices to decode, in order.
    pending: VecDeque<usize>,
    /// Textures a worker has taken and not yet put in `items`.
    decoding: usize,
    /// Which textures were queued once (decoded, decoding, waiting or failed): never again.
    queued: Vec<bool>,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Decodes the textures of a scene in the background. Dropping it, or [`cancel`](Self::cancel),
/// stops the workers after the image they are decoding.
pub struct TextureStream {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    needs: Vec<TextureNeed>,
    total: usize,
    /// The layers `set_layers` last queued for.
    layers: Mutex<Option<ModelLayers>>,
}

impl TextureStream {
    /// Starts decoding the textures of `scene` that `layers` need, colour first. `wake` is called from
    /// a worker thread once for every texture queued: ask the
    /// host for a redraw there (an idle callback, a `setNeedsDisplay`), do not touch GL, and do not
    /// call this stream's `cancel` or `drop` from it (that would wait for itself). After
    /// [`cancel`](Self::cancel) or the drop has returned `wake` is never running and never starts
    /// again, so it may hold the host's objects. The redraw that follows must call
    /// [`poll`](Self::poll) until it returns `None`: one redraw may serve several wakes.
    ///
    /// The workers stay (asleep) until the stream is dropped, so a host that wants
    /// [`set_layers`](Self::set_layers) to work keeps the stream for as long as the model is open.
    pub fn start(
        scene: &Scene,
        layers: ModelLayers,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self::start_with(scene, layers, wake, WORKERS)
    }

    fn start_with(
        scene: &Scene,
        layers: ModelLayers,
        wake: impl Fn() + Send + Sync + 'static,
        workers: usize,
    ) -> Self {
        let textures: Arc<[Texture]> = scene.textures.as_slice().into();
        let wake: Wake = Arc::new(wake);
        let count = workers.min(textures.len());
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                queued: vec![false; textures.len()],
                ..Queue::default()
            }),
            room: Condvar::new(),
            cancelled: AtomicBool::new(false),
            wake_gate: Mutex::new(()),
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
        let stream = Self {
            shared,
            workers,
            needs: scene.texture_needs(),
            total: textures.len(),
            layers: Mutex::new(None),
        };
        stream.set_layers(layers);
        stream
    }

    /// Queues the textures `layers` need that were never decoded (the ones a layer that was off
    /// leaves out), colour first. A call with the layers it already has does nothing, so it is safe
    /// on every draw. What was decoded stays: switching a layer off frees nothing and switching it
    /// back on is instant.
    pub fn set_layers(&self, layers: ModelLayers) {
        {
            let mut last = lock(&self.layers);
            if *last == Some(layers) {
                return;
            }
            *last = Some(layers);
        }
        if self.workers.is_empty() {
            return;
        }
        let mut q = lock(&self.shared.queue);
        if self.shared.cancelled.load(Ordering::Acquire) {
            return;
        }
        let mut wanted: Vec<(u8, usize)> = (0..self.needs.len())
            .filter(|&i| !q.queued[i] && self.needs[i].is_needed(layers))
            .map(|i| (self.needs[i].rank(layers), i))
            .collect();
        // By rank, then in the order of the file.
        wanted.sort_unstable();
        for (_, i) in wanted {
            q.queued[i] = true;
            q.pending.push_back(i);
        }
        drop(q);
        self.shared.room.notify_all();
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

    /// True when nothing is waiting to be decoded, nothing is being decoded and everything decoded
    /// has been collected. It can turn false again after [`set_layers`](Self::set_layers).
    pub fn is_done(&self) -> bool {
        let q = lock(&self.shared.queue);
        q.pending.is_empty() && q.decoding == 0 && q.items.is_empty()
    }

    /// How many textures the scene has.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Stops the workers (the one that is decoding finishes its image first) and drops what is queued.
    pub fn cancel(&self) {
        let mut q = lock(&self.shared.queue);
        self.shared.cancelled.store(true, Ordering::Release);
        q.items.clear();
        q.pending.clear();
        q.bytes = 0;
        drop(q);
        self.shared.room.notify_all();
        // Waits for a `wake` that is running now; the ones after it see the flag and stay quiet.
        drop(lock(&self.shared.wake_gate));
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
    loop {
        let index = {
            let mut q = lock(&shared.queue);
            loop {
                if shared.cancelled.load(Ordering::Acquire) {
                    return;
                }
                if let Some(index) = q.pending.pop_front() {
                    q.decoding += 1;
                    break index;
                }
                // No timeout: every change a worker waits for (work queued, room made, cancel) is
                // made under the queue lock and followed by `notify_all`, and the worker tests its
                // condition under that same lock, so a wake-up cannot fall between the test and the
                // wait.
                q = shared.room.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        // A panic in a decoder must not take the thread (and the `decoding` count) with it.
        let result = std::panic::catch_unwind(|| decode_scene_texture(&textures[index]))
            .unwrap_or_else(|_| Err(ModelError::Malformed("the texture decoder failed".into())));
        let item = StreamedTexture { index, result };
        let bytes = pixel_bytes(&item);
        let mut q = lock(&shared.queue);
        // Wait for room, unless nothing is queued (an image bigger than the limit goes alone).
        while !shared.cancelled.load(Ordering::Acquire)
            && !q.items.is_empty()
            && q.bytes + bytes > PENDING_BYTES
        {
            q = shared.room.wait(q).unwrap_or_else(|e| e.into_inner());
        }
        q.decoding -= 1;
        if shared.cancelled.load(Ordering::Acquire) {
            // What was decoded is dropped, but the count must reach zero: `is_done` is true after a cancel.
            return;
        }
        q.bytes += bytes;
        q.items.push_back(item);
        drop(q);
        wake_unless_cancelled(shared, wake);
    }
}

fn wake_unless_cancelled(shared: &Shared, wake: &(dyn Fn() + Send + Sync)) {
    let _gate = lock(&shared.wake_gate);
    if !shared.cancelled.load(Ordering::Acquire) {
        wake();
    }
}

/// The texture shrunk by box halving (each side halved, 2 x 2 texels averaged, until both sides are
/// at most `max_side`), or `None` when it fits already. Both renderers use it for the textures a GPU
/// cannot take (`GL_MAX_TEXTURE_SIZE`, `D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION`): a shrunk texture
/// shows, a refused one would leave the part white. Averages the encoded sRGB bytes, which is
/// close enough for a level that is only a fallback.
pub fn fit_to_limit(texture: &DecodedTexture, max_side: u32) -> Option<DecodedTexture> {
    let max_side = max_side.max(1);
    if texture.width <= max_side && texture.height <= max_side {
        return None;
    }
    if texture.rgba.len() as u64 != u64::from(texture.width) * u64::from(texture.height) * 4 {
        return None;
    }
    let mut current: Option<DecodedTexture> = None;
    loop {
        let src = current.as_ref().unwrap_or(texture);
        if src.width <= max_side && src.height <= max_side {
            return current;
        }
        let (w, h) = ((src.width / 2).max(1), (src.height / 2).max(1));
        let mut out = vec![0u8; w as usize * h as usize * 4];
        for y in 0..h {
            for x in 0..w {
                // An odd last row or column has one texel in that direction (a side of 1 stays 1).
                let xs = [(x * 2).min(src.width - 1), (x * 2 + 1).min(src.width - 1)];
                let ys = [(y * 2).min(src.height - 1), (y * 2 + 1).min(src.height - 1)];
                for c in 0..4 {
                    let sum: u32 = ys
                        .iter()
                        .flat_map(|&yy| xs.iter().map(move |&xx| (xx, yy)))
                        .map(|(xx, yy)| {
                            u32::from(
                                src.rgba[(yy as usize * src.width as usize + xx as usize) * 4 + c],
                            )
                        })
                        .sum();
                    out[(y as usize * w as usize + x as usize) * 4 + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        current = Some(DecodedTexture {
            width: w,
            height: h,
            rgba: out,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{
        AlphaMode, Bounds, Material, ModelFormat, ModelLayer, Relief, Shadow, TextureRef,
        TextureRole, TextureSource, UpAxis, Wrap,
    };
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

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
        with_role(bytes, TextureRole::Color)
    }

    fn with_role(bytes: Vec<u8>, role: TextureRole) -> Texture {
        Texture {
            source: TextureSource::Embedded {
                bytes: bytes.into(),
                mime: None,
            },
            wrap_s: Wrap::Repeat,
            wrap_t: Wrap::Repeat,
            role,
        }
    }

    fn reference(texture: u32) -> TextureRef {
        TextureRef {
            texture,
            transform: None,
        }
    }

    fn scene(textures: Vec<Texture>, materials: Vec<Material>) -> Scene {
        Scene {
            format: ModelFormat::Stl,
            vertices: Vec::new(),
            indices: Vec::new(),
            parts: Vec::new(),
            materials,
            textures,
            bounds: Bounds::default(),
            up: UpAxis::Y,
            warnings: Vec::new(),
            vertex_colors: false,
            points: Vec::new(),
            cloud: Default::default(),
        }
    }

    /// A scene whose textures are all colour textures of one material each.
    fn colour_scene(textures: Vec<Texture>) -> Scene {
        let materials = (0..textures.len() as u32)
            .map(|t| Material {
                base_color_texture: Some(reference(t)),
                ..Material::default()
            })
            .collect();
        scene(textures, materials)
    }

    /// One material with a texture in each slot: 0 colour, 1 relief, 2 metal and shadows, 3 glow.
    fn layered_scene() -> Scene {
        let textures = vec![
            // Written in an order that is not the order they are wanted in.
            with_role(png(4, 4), TextureRole::Glow),
            with_role(png(4, 4), TextureRole::Data),
            with_role(png(4, 4), TextureRole::Normal),
            with_role(png(4, 4), TextureRole::Color),
        ];
        let material = Material {
            base_color_texture: Some(reference(3)),
            relief: Some(Relief {
                texture: reference(2),
                scale: 1.0,
            }),
            metal_texture: Some(reference(1)),
            shadow: Some(Shadow {
                texture: reference(1),
                strength: 1.0,
            }),
            glow_texture: Some(reference(0)),
            emissive: [1.0; 3],
            ..Material::default()
        };
        scene(textures, vec![material])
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

    fn wait_done(stream: &TextureStream) {
        let start = Instant::now();
        while !stream.is_done() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(stream.is_done());
    }

    #[test]
    fn every_texture_arrives_once_and_the_host_is_woken() {
        let scene = colour_scene((1..=5).map(|n| texture(png(n * 4, n * 2))).collect());
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let stream = TextureStream::start(&scene, ModelLayers::ALL, move || {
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
        wait_done(&stream);
        assert!(wakes.load(Ordering::Relaxed) >= 5);
    }

    #[test]
    fn a_bad_texture_is_an_error_and_the_rest_still_arrive() {
        let scene = colour_scene(vec![
            texture(png(4, 4)),
            texture(b"not an image".to_vec()),
            texture(png(8, 8)),
        ]);
        let stream = TextureStream::start(&scene, ModelLayers::ALL, || {});
        let got = collect(&stream, 3);
        assert_eq!(got.len(), 3);
        assert!(got.iter().find(|t| t.index == 1).unwrap().result.is_err());
        assert!(got.iter().find(|t| t.index == 2).unwrap().result.is_ok());
    }

    #[test]
    fn cancelling_stops_the_workers_and_drops_what_is_queued() {
        // A worker cancelled in the middle of a decode must still give its slot back: the stream
        // is done after a cancel, whatever the workers were doing. Many rounds, so that the cancel
        // lands at every point of the decode.
        let scene = colour_scene((0..6).map(|_| texture(png(256, 256))).collect());
        for round in 0..400u64 {
            let stream = TextureStream::start(&scene, ModelLayers::ALL, || {});
            std::thread::sleep(Duration::from_micros(round % 40 * 50));
            stream.cancel();
            wait_done(&stream);
            assert!(stream.poll().is_none());
            // Nothing is queued after a cancel, so it stays done.
            stream.set_layers(ModelLayers::NONE);
            stream.set_layers(ModelLayers::ALL);
            assert!(stream.is_done());
        }
    }

    #[test]
    fn workers_that_wait_are_woken_by_every_change_they_wait_for() {
        // One worker, so that the second texture waits for the first and the queue is empty after
        // it: a wake-up for new work (set_layers), for room (poll) and for the end (drop) must all
        // reach a worker that has no timeout to fall back on.
        let scene = layered_scene();
        let stream =
            TextureStream::start_with(&scene, ModelLayers::only(ModelLayer::Color), || {}, 1);
        assert_eq!(collect(&stream, 1).len(), 1);
        wait_done(&stream);
        std::thread::sleep(Duration::from_millis(60));
        stream.set_layers(ModelLayers::ALL);
        let rest = collect(&stream, 3);
        assert_eq!(rest.len(), 3, "a sleeping worker woke up for new work");
        drop(stream);
    }

    #[test]
    fn after_cancel_the_host_is_never_woken_again() {
        let scene = colour_scene((0..40).map(|_| texture(png(64, 64))).collect());
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let stream = TextureStream::start(&scene, ModelLayers::ALL, move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        std::thread::sleep(Duration::from_millis(30));
        stream.cancel();
        let at_cancel = wakes.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(wakes.load(Ordering::Relaxed), at_cancel);
        // A layer turned on afterwards queues nothing either.
        stream.set_layers(ModelLayers::NONE);
        stream.set_layers(ModelLayers::ALL);
        std::thread::sleep(Duration::from_millis(50));
        assert!(stream.poll().is_none());
    }

    #[test]
    fn a_layer_that_is_off_is_not_decoded_and_turning_it_on_decodes_only_what_is_missing() {
        let scene = layered_scene();
        let stream = TextureStream::start(
            &scene,
            ModelLayers::only(ModelLayer::Color).with(ModelLayer::Relief),
            || {},
        );
        let first = collect(&stream, 2);
        assert_eq!(first.len(), 2);
        wait_done(&stream);
        std::thread::sleep(Duration::from_millis(30));
        assert!(stream.poll().is_none(), "metal, shadows and glow stay off");
        let mut indices: Vec<_> = first.iter().map(|t| t.index).collect();
        indices.sort_unstable();
        assert_eq!(indices, [2, 3]);

        // The same layers again and a layer switched off change nothing.
        stream.set_layers(ModelLayers::only(ModelLayer::Color).with(ModelLayer::Relief));
        stream.set_layers(ModelLayers::only(ModelLayer::Color));
        assert!(stream.is_done());

        // Metal wants the shared data image (once, for metal and shadows); colour and relief are
        // not decoded again.
        stream.set_layers(ModelLayers::ALL.without(ModelLayer::Glow));
        let more = collect(&stream, 1);
        assert_eq!(more[0].index, 1);
        wait_done(&stream);
        assert!(stream.poll().is_none());

        stream.set_layers(ModelLayers::ALL);
        assert_eq!(collect(&stream, 1)[0].index, 0);
        wait_done(&stream);
        std::thread::sleep(Duration::from_millis(30));
        assert!(stream.poll().is_none(), "four textures in all, none twice");
    }

    #[test]
    fn textures_come_colour_first_then_relief_metal_and_glow() {
        let scene = layered_scene();
        let stream = TextureStream::start_with(&scene, ModelLayers::ALL, || {}, 1);
        let order: Vec<_> = collect(&stream, 4).iter().map(|t| t.index).collect();
        // Colour (3), relief (2), the data image of metal and shadows (1), glow (0).
        assert_eq!(order, [3, 2, 1, 0]);
    }

    #[test]
    fn the_alpha_of_a_colour_texture_is_decoded_with_the_colour_layer_off() {
        let mut scene = colour_scene(vec![texture(png(4, 4)), texture(png(4, 4))]);
        scene.materials[0].alpha = AlphaMode::Mask(0.5);
        let stream = TextureStream::start(&scene, ModelLayers::NONE, || {});
        let got = collect(&stream, 1);
        assert_eq!(got[0].index, 0, "the masked material's texture shapes it");
        wait_done(&stream);
        std::thread::sleep(Duration::from_millis(30));
        assert!(stream.poll().is_none(), "the opaque one is not needed");
    }

    #[test]
    fn a_texture_over_the_limit_is_halved_until_it_fits() {
        let texture = DecodedTexture {
            width: 9,
            height: 4,
            rgba: (0..9 * 4 * 4).map(|i| (i % 251) as u8).collect(),
        };
        assert!(fit_to_limit(&texture, 16).is_none());
        let small = fit_to_limit(&texture, 2).unwrap();
        assert_eq!((small.width, small.height), (2, 1));
        assert_eq!(small.rgba.len(), 8);
        // A flat colour stays flat through the averaging.
        let flat = DecodedTexture {
            width: 8,
            height: 8,
            rgba: vec![200; 8 * 8 * 4],
        };
        assert!(
            fit_to_limit(&flat, 1)
                .unwrap()
                .rgba
                .iter()
                .all(|&b| b == 200)
        );
    }

    #[test]
    fn an_empty_scene_has_nothing_to_wait_for() {
        let stream = TextureStream::start(&scene(Vec::new(), Vec::new()), ModelLayers::ALL, || {});
        assert!(stream.is_done());
        assert!(stream.poll().is_none());
        assert_eq!(stream.total(), 0);
    }
}
