//! The open 3D model: its scene, the orbit camera and the view switches, and the `Player` methods the
//! apps drive them with. mpv holds no file while a model is open; the host draws the model.

use super::load::LoadedModel;
use super::*;
use crate::model3d::{
    DepthRange, MIN_BUDGET, MOVING_BUDGET, ModelFrame, ModelLayer, ModelLayers, OrbitCamera, Scene,
};
use crate::video360::look::ZOOM_STEP;
use std::time::{Duration, Instant};

/// The slow turntable, degrees per second.
pub const AUTO_ROTATE_DEG_PER_SEC: f64 = 20.0;
/// A tick that comes later than this (a hidden window, a stalled host) advances the animations by this
/// much only, so nothing jumps.
const MAX_TICK_SECONDS: f64 = 0.1;

/// What the view switches say, for the buttons and menu items of a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelViewState {
    /// The triangles are drawn as edges.
    pub wireframe: bool,
    /// The slow turntable runs.
    pub auto_rotate: bool,
    /// The layers of the look that are on, among the ones the file has.
    pub layers: ModelLayers,
    /// The layers the file has: only these can be switched.
    pub available: ModelLayers,
    /// The file has triangles: only then does the wireframe mean anything (a cloud has no edges).
    pub triangles: bool,
}

struct ViewCtl {
    camera: OrbitCamera,
    wireframe: bool,
    auto_rotate: bool,
    /// The layers the user has on, for every layer (also the ones this file lacks, which keep the
    /// choice for the next file).
    layers: ModelLayers,
    /// A drag (orbit or pan) is on.
    dragging: bool,
    /// The last tick found the camera moving: when it stops, the picture is drawn once more, whole.
    was_moving: bool,
    /// When the camera was last moved by an input that is not a drag (a wheel step, a key): a big
    /// cloud counts as moving for `SETTLE` after it.
    moved_at: Option<Instant>,
    /// Points a moving frame draws of a big cloud, adapted to the time between frames.
    budget: usize,
    /// When the last frame of the movement under way was asked for.
    last_frame: Option<Instant>,
    /// Inputs that moved the camera since that frame: two or more mean the moves queued up.
    moves: u32,
    /// Something changed that the host has not drawn yet.
    dirty: bool,
    /// When the animations were last advanced; `None` while none runs.
    last_tick: Option<f64>,
    /// The aspect ratio the fitted view was made for (never above 1: a wider viewport fits by height).
    fit_aspect: f64,
}

/// The model that is open: shared by the engine and the host that draws it. Every method takes a short
/// lock and never blocks on mpv or on the file lock, so a host calls them from its UI or GL thread.
pub struct ModelView {
    /// The loaded model, as the renderer uploads it.
    pub scene: Arc<Scene>,
    /// The layers the file has (`Scene::layers`, worked out once).
    available: ModelLayers,
    /// The cloud has more points than a moving frame needs to draw whole: only then do the budget
    /// and the settling after a step matter.
    big_cloud: bool,
    ctl: Mutex<ViewCtl>,
}

/// A big cloud is drawn whole once the camera has been still this long.
const SETTLE: Duration = Duration::from_millis(150);
/// Frames of a drag or an animation further apart than this are not one movement.
const SAME_MOVEMENT: Duration = Duration::from_millis(100);
/// Frames slower than this halve the budget, quicker than `FAST_FRAME` give it back.
const SLOW_FRAME: Duration = Duration::from_millis(25);
const FAST_FRAME: Duration = Duration::from_millis(20);

/// A viewport the maths can use: positive and finite sides. Input in any other (a window that is being
/// created or hidden) is ignored.
fn sane_viewport((w, h): (f64, f64)) -> Option<(f64, f64)> {
    (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((w, h))
}

impl ModelView {
    /// A view framing `scene`, with every layer on.
    pub fn new(scene: Scene) -> Self {
        Self::with_layers(scene, ModelLayers::ALL)
    }

    /// A view framing `scene` with the layers `layers` on (the choice of the user so far).
    pub fn with_layers(scene: Scene, layers: ModelLayers) -> Self {
        let camera = OrbitCamera::new(&scene.bounds, scene.up, 1.0);
        Self {
            available: scene.layers(),
            big_cloud: scene.point_count() > MIN_BUDGET,
            scene: Arc::new(scene),
            ctl: Mutex::new(ViewCtl {
                camera,
                wireframe: false,
                auto_rotate: false,
                layers,
                dragging: false,
                was_moving: false,
                moved_at: None,
                budget: MOVING_BUDGET,
                last_frame: None,
                moves: 0,
                dirty: true,
                last_tick: None,
                fit_aspect: 1.0,
            }),
        }
    }

    /// The host holds a drag already when the model opens: the new view starts out moving.
    pub fn set_dragging(&self, on: bool) {
        self.change(|c| c.dragging = on);
    }

    /// An input moved the camera: it counts as moving for a moment.
    fn moved(c: &mut ViewCtl) {
        c.moved_at = Some(Instant::now());
        c.moves += 1;
    }

    fn change(&self, f: impl FnOnce(&mut ViewCtl)) {
        let mut c = lock(&self.ctl);
        f(&mut c);
        c.dirty = true;
    }

    /// The switches as they are now.
    pub fn state(&self) -> ModelViewState {
        let c = lock(&self.ctl);
        ModelViewState {
            wireframe: c.wireframe,
            auto_rotate: c.auto_rotate,
            layers: c.layers.intersection(self.available),
            available: self.available,
            triangles: self.scene.has_triangles(),
        }
    }

    /// Switches a layer. Returns the choice of the user for every layer (what the next model opens
    /// with), or `None` and no change when the file does not have the layer.
    pub fn toggle_layer(&self, layer: ModelLayer) -> Option<ModelLayers> {
        if !self.available.contains(layer) {
            return None;
        }
        let mut chosen = None;
        self.change(|c| {
            c.layers = c.layers.toggled(layer);
            chosen = Some(c.layers);
        });
        chosen
    }

    /// A drag starts: coasting and a reset stop, and the turntable too (the user takes over).
    pub fn begin_drag(&self) {
        self.change(|c| {
            c.auto_rotate = false;
            c.dragging = true;
            c.camera.begin_drag();
        });
    }

    /// Turns the model for a pointer move of `(dx, dy)` pixels in a viewport of `viewport` pixels, at
    /// `now` seconds on the host's clock (the same clock as [`ModelView::release`] and
    /// [`ModelView::tick`]).
    pub fn orbit(&self, dx: f64, dy: f64, viewport: (f64, f64), now: f64) {
        let Some((w, h)) = sane_viewport(viewport) else {
            return;
        };
        self.change(|c| {
            Self::moved(c);
            c.camera.orbit_drag_at(dx, dy, w, h, now);
        });
    }

    /// Moves the model in the view plane so the point under the pointer follows it.
    pub fn pan(&self, dx: f64, dy: f64, viewport: (f64, f64)) {
        let Some(viewport) = sane_viewport(viewport) else {
            return;
        };
        self.change(|c| {
            Self::moved(c);
            c.camera.pan_drag(dx, dy, viewport);
        });
    }

    /// The drag ends at `now`: the model keeps turning when the pointer was moving.
    pub fn release(&self, now: f64) {
        self.change(|c| {
            c.dragging = false;
            c.camera.release(now);
        });
    }

    /// Zooms by wheel notches (positive in) towards `pointer`, pixels from the top left of the viewport.
    pub fn zoom_steps(&self, steps: f64, pointer: (f64, f64), viewport: (f64, f64)) {
        let Some(viewport) = sane_viewport(viewport) else {
            return;
        };
        self.change(|c| {
            Self::moved(c);
            c.camera.zoom_at(steps, pointer, viewport);
        });
    }

    /// Zooms by a factor (above 1 in), as a pinch gives it, towards `pointer`. A factor that is not a
    /// positive finite number does nothing.
    pub fn zoom_factor(&self, factor: f64, pointer: (f64, f64), viewport: (f64, f64)) {
        if factor.is_finite() && factor > 0.0 {
            self.zoom_steps(factor.ln() / ZOOM_STEP.ln(), pointer, viewport);
        }
    }

    /// Turns by whole key steps (`look::KEY_STEP_DEG` each): positive yaw moves the eye to the right,
    /// positive pitch up. The turntable stops.
    pub fn key_orbit(&self, dyaw_steps: f64, dpitch_steps: f64) {
        self.change(|c| {
            c.auto_rotate = false;
            Self::moved(c);
            c.camera.key_orbit(dyaw_steps, dpitch_steps);
        });
    }

    /// Back to the fitted view, eased over a quarter of a second.
    pub fn reset(&self) {
        self.change(|c| c.camera.reset_animated());
    }

    /// Draws the edges of the triangles instead of their faces. A scene without triangles has no
    /// edges: nothing changes.
    pub fn set_wireframe(&self, on: bool) {
        if self.scene.has_triangles() {
            self.change(|c| c.wireframe = on);
        }
    }

    /// Starts or stops the slow turntable (it also stops by itself when the user drags).
    pub fn set_auto_rotate(&self, on: bool) {
        self.change(|c| c.auto_rotate = on);
    }

    /// Whether [`ModelView::tick`] has to be called again soon: a reset or coasting runs, or the turntable, or the
    /// last picture of a big cloud was drawn in part. The host asks after it has drawn, when the moment to settle may
    /// just be over: the last tick still found the camera moving, so the whole picture is yet to come.
    pub fn is_animating(&self) -> bool {
        let c = lock(&self.ctl);
        let partial = self.big_cloud && c.was_moving && !c.dragging;
        c.auto_rotate || c.camera.is_animating() || self.settling(&c) || partial
    }

    /// A big cloud is still drawn in part: a step moved the camera less than `SETTLE` ago.
    fn settling(&self, c: &ViewCtl) -> bool {
        self.big_cloud && c.moved_at.is_some_and(|t| t.elapsed() < SETTLE)
    }

    /// The camera is moving: a drag, an animation, the turntable, or a step a moment ago.
    fn moving(&self, c: &ViewCtl) -> bool {
        c.dragging || c.auto_rotate || c.camera.is_animating() || self.settling(c)
    }

    /// Advances the animations to `now` seconds on the host's clock and returns whether the picture
    /// changed since the last call (also by an input), so the host draws it again. Cheap: call it on
    /// every redraw and on a timer while [`ModelView::is_animating`].
    pub fn tick(&self, now: f64) -> bool {
        let mut c = lock(&self.ctl);
        let dt = match c.last_tick {
            Some(before) if now.is_finite() => (now - before).clamp(0.0, MAX_TICK_SECONDS),
            _ => 0.0,
        };
        let mut changed = c.camera.tick(dt);
        if c.auto_rotate && !c.camera.is_animating() {
            c.camera.spin(AUTO_ROTATE_DEG_PER_SEC * dt);
            changed |= dt > 0.0;
        }
        c.last_tick =
            (now.is_finite() && (c.auto_rotate || c.camera.is_animating())).then_some(now);
        // A picture that was drawn in part while the camera moved is drawn whole once it rests.
        let moving = self.moving(&c);
        changed |= std::mem::replace(&mut c.was_moving, moving) && !moving;
        std::mem::take(&mut c.dirty) | changed
    }

    /// What a renderer needs to draw the model in a viewport of `width` x `height` pixels: the view and
    /// projection (in the depth range of the renderer's API), the eye, the light and the wireframe switch.
    pub fn frame(&self, width: f64, height: f64, depth: DepthRange) -> ModelFrame {
        // Only drawing falls back to a square of 1: a frame is always asked for.
        let (width, height) = sane_viewport((width, height)).unwrap_or((1.0, 1.0));
        let aspect = width / height;
        let mut c = lock(&self.ctl);
        let fit = aspect.min(1.0);
        if (fit - c.fit_aspect).abs() > 1e-3 {
            c.fit_aspect = fit;
            c.camera.refit(fit);
        }
        let view = c.camera.view_matrix();
        let budget = self.next_budget(&mut c, Instant::now());
        ModelFrame {
            view,
            projection: c.camera.projection_matrix(aspect, depth),
            eye: c.camera.eye_position(),
            light: crate::model3d::light_for_view(&view),
            wireframe: c.wireframe && self.scene.has_triangles(),
            // A layer the file lacks changes nothing when it is off, but a look "off" is not the
            // plain one (colour off is clay): the frame has it on.
            layers: c.layers.union(self.available.complement()),
            point_budget: budget,
        }
    }
}

impl ModelView {
    /// The points the next frame may draw. While the camera moves continuously (a drag, an
    /// animation, the turntable) the time since the last frame tells how fast the renderer is: a
    /// frame that came later than `SLOW_FRAME` halves the budget when the renderer was the
    /// bottleneck (an animation, the turntable or inertia, where frames are asked for all the time,
    /// or a drag with two or more moves queued since the last frame); with one move per frame the
    /// gap is the user's pace and says nothing. One sooner than `FAST_FRAME` gives a quarter back,
    /// between `MIN_BUDGET` and `MOVING_BUDGET`. A single step (a wheel notch, a key) says nothing
    /// about the speed either. At rest: all points.
    fn next_budget(&self, c: &mut ViewCtl, now: Instant) -> usize {
        if !self.big_cloud || !self.moving(c) {
            // Every movement starts from the most: a step has no frame time to learn from, and
            // the slow frames of an earlier drag may have been the user's pace, not the renderer's.
            c.last_frame = None;
            c.budget = MOVING_BUDGET;
            return usize::MAX;
        }
        let animated = c.auto_rotate || c.camera.is_animating();
        let continuous = c.dragging || animated;
        let queued = std::mem::take(&mut c.moves) >= 2;
        if let (true, Some(before)) = (continuous, c.last_frame.replace(now)) {
            let dt = now.duration_since(before);
            if dt < SAME_MOVEMENT {
                c.budget = if dt > SLOW_FRAME {
                    if !(animated || queued) {
                        return c.budget;
                    }
                    (c.budget / 2).max(MIN_BUDGET)
                } else if dt < FAST_FRAME {
                    (c.budget + c.budget / 4).min(MOVING_BUDGET)
                } else {
                    c.budget
                };
            }
        } else if !continuous {
            c.last_frame = None;
        }
        c.budget
    }
}

impl Shared {
    /// A 3D model is open: mpv holds no file. Reads the model's own slot, never `file`.
    pub(super) fn model_open(&self) -> bool {
        lock(&self.model).is_some()
    }

    /// The one place that opens or closes the model slot. The caller holds the `file` lock (`_file`), so
    /// the slot changes together with the rest of the load.
    pub(super) fn set_model(&self, _file: &mut FileCtx, model: Option<Arc<ModelView>>) {
        if let Some(view) = &model {
            view.set_dragging(self.model_dragging.load(Ordering::SeqCst));
        }
        *lock(&self.model) = model;
        self.model_epoch.fetch_add(1, Ordering::SeqCst);
    }

    /// An mpv event that was being handled while a model opened may have written the state of the file
    /// the model replaced: put the model's state back. Event thread.
    pub(super) fn reassert_model_state(&self) {
        let _file = lock(&self.file);
        if !self.model_open() {
            return;
        }
        let mut st = lock(&self.state);
        st.position = 0.0;
        st.duration = 0.0;
        st.eof_reached = false;
        st.buffering = false;
        st.buffered = 0.0;
        st.address_seekable = false;
        st.address_preview = false;
        st.audio_passthrough = false;
        st.audio_track = None;
        st.subtitle_track = None;
        st.secondary_subtitle_track = None;
        st.motion = false;
        st.slideshow = false;
    }

    /// Makes a parsed model the open file, under the file lock. mpv is stopped (it keeps no file of
    /// the previous one and nothing of it reaches the listener any more); if that fails nothing
    /// changes and the previous file stays open. The listener hears of the file on the event thread
    /// (see [`Shared::check_model_loaded`]).
    pub(super) fn load_model(
        &self,
        f: &mut FileCtx,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        model: LoadedModel,
    ) -> Result<()> {
        self.cancel_blend();
        self.record_resume(f);
        let prev_iv = {
            let mut iv = lock(&self.image_view);
            let prev = (iv.loaded, iv.is_image, iv.dirty);
            iv.loaded = false;
            iv.is_image = false;
            iv.dirty = false;
            prev
        };
        // Wait for any in-flight view push for the previous image before mpv is stopped.
        drop(lock(&self.v360_apply));
        if let Err(e) = self.mpv.command(&["stop"]) {
            let mut iv = lock(&self.image_view);
            (iv.loaded, iv.is_image, iv.dirty) = prev_iv;
            return Err(CoreError::OpenRefused(e.to_string()));
        }
        self.cancel_level_track();
        self.edit_replaced();
        self.clear_finished_edit();
        let identity = path.to_string_lossy().into_owned();
        f.generation += 1;
        f.opens += 1;
        f.paused_by_cast = false;
        self.hand_over_loads(f.generation, false);
        self.set_model(f, Some(model.view));
        f.reset_for_model();
        self.cancel_hdr_rendering();
        // The photo that was on screen has gone: a turn of it that waits is written at once.
        self.rotation_begin(None);
        if let Some(mut playlist) = playlist {
            playlist.set_current_path(path);
            playlist.set_repeat(f.repeat);
            playlist.set_shuffle(f.shuffle);
            f.playlist = Some(playlist);
        }
        if self.stop_slideshow_locked() {
            self.notify_state_async();
        }
        {
            let mut v = lock(&self.v360);
            v.override_ = None;
            v.detected = None;
            v.picture = false;
            v.track = None;
            v.dynamic = None;
        }
        // The projection of the file before goes: a model is no sphere.
        self.apply_projection(false);
        {
            let mut st = lock(&self.state);
            st.path = Some(identity.clone());
            st.position = 0.0;
            st.duration = 0.0;
            st.eof_reached = false;
            st.buffering = false;
            st.buffered = 0.0;
            st.address_seekable = false;
            st.address_preview = false;
            st.audio_passthrough = false;
            st.audio_track = None;
            st.subtitle_track = None;
            st.secondary_subtitle_track = None;
            st.slideshow = false;
            st.motion = false;
        }
        let info = model_media_info(identity, model.details);
        f.kind = Some(info.kind);
        f.model_pending = Some(info);
        self.notify_state_async();
        self.repaint();
        Ok(())
    }

    /// Event thread: tells the listener that the model is open. It runs after the mpv events that were
    /// waiting have been dealt with (those of the file the model replaced are dropped), so the listener
    /// hears of the previous file's last events, if any, before this one. Returns whether it did.
    pub(super) fn check_model_loaded(&self) -> bool {
        let info = {
            let mut f = lock(&self.file);
            if !self.model_open() {
                return false;
            }
            let Some(mut info) = f.model_pending.take() else {
                return false;
            };
            info.loaded_at = Instant::now();
            f.loaded_at = Some(info.loaded_at);
            f.skipped = 0;
            info
        };
        self.call_listener("on_file_loaded", |l| l.on_file_loaded(info));
        true
    }
}

impl FileCtx {
    /// A model is the open file: nothing of the file before it, or of mpv's loading of it, is left.
    pub(super) fn reset_for_model(&mut self) {
        self.address = None;
        self.joined_path = None;
        self.joined_start = None;
        self.joined_parts.clear();
        self.carry_speed = false;
        self.software_decode = false;
        self.merged_main = None;
        self.merged_plan = None;
        self.watch = None;
        self.preview = None;
        self.preview_failed = false;
        self.position_carried = false;
        self.slow_notice_pending = false;
        self.returned = None;
        self.elsewhere = None;
        self.insta = InstaFile::default();
        self.loaded = false;
        self.loaded_at = None;
        self.image = None;
        self.motion = None;
        self.motion_play = None;
        self.motion_tracks = None;
        self.gain_map = None;
        self.rendering_waiting = None;
        self.converted_from = None;
        self.sensor = None;
        self.develop_pending = false;
        self.slideshow_shown = false;
        self.key = None;
        self.guard = None;
        self.pending = None;
        self.model_pending = None;
        self.chosen = None;
        self.tracks = Vec::new();
        self.observed_tracks = None;
        self.detect = None;
        self.level_source = None;
        self.level_request = None;
        self.log_notice = None;
        self.seek_flag = false;
        self.eof_notified = false;
        self.at_end = false;
    }
}

/// True for the mpv events that are about the file mpv played before the model, or about a file it no
/// longer has, and that must not reach the listener or the state while a model is open. Volume and mute
/// are the player's own and stay.
pub(super) fn ignored_while_model_open(ev: &MpvEvent) -> bool {
    match ev {
        MpvEvent::StartFile
        | MpvEvent::FileLoaded
        | MpvEvent::EndFile { .. }
        | MpvEvent::PlaybackRestart => true,
        MpvEvent::PropertyChange { name, .. } => !matches!(name.as_str(), "volume" | "mute"),
        _ => false,
    }
}

impl Player {
    /// The shared state, or `None` while a 3D model is open: mpv holds no file then, and a command meant
    /// for the playing file must do nothing (a property set on an idle mpv would stay for the next file).
    pub(super) fn playing(&self) -> Result<Option<&Shared>> {
        let s = self.alive()?;
        Ok((!s.model_open()).then_some(s))
    }

    /// The model that is open, `None` when the open file is not a model. A host that draws it asks this
    /// each time it draws (it changes when another file opens) and calls the methods of [`ModelView`]
    /// or the `model_*` ones below.
    pub fn model(&self) -> Option<Arc<ModelView>> {
        if self.shared.stop.load(Ordering::SeqCst) {
            return None;
        }
        lock(&self.shared.model).clone()
    }

    /// Runs `f` while this thread holds the lock of the open file, as a load does. For tests that check
    /// that the model's own calls never wait for it.
    #[doc(hidden)]
    pub fn with_file_locked<R>(&self, f: impl FnOnce() -> R) -> R {
        let _file = lock(&self.shared.file);
        f()
    }

    /// Runs `f` on the open model and asks the host to draw again. Does nothing when none is open.
    fn with_model(&self, f: impl FnOnce(&ModelView)) {
        if let Some(model) = self.model() {
            f(&model);
            self.shared.repaint();
        }
    }

    /// A drag of the model starts (see [`ModelView::begin_drag`]).
    pub fn model_begin_drag(&self) {
        self.shared.model_dragging.store(true, Ordering::SeqCst);
        self.with_model(ModelView::begin_drag);
    }

    /// Turns the model for a pointer move of `(dx, dy)` pixels (see [`ModelView::orbit`]); `now` is
    /// seconds on any steady clock the host also gives to [`Player::model_release`] and [`Player::model_tick`].
    pub fn model_orbit(&self, dx: f64, dy: f64, viewport: (f64, f64), now: f64) {
        self.with_model(|m| m.orbit(dx, dy, viewport, now));
    }

    /// Moves the model in the view plane (see [`ModelView::pan`]).
    pub fn model_pan(&self, dx: f64, dy: f64, viewport: (f64, f64)) {
        self.with_model(|m| m.pan(dx, dy, viewport));
    }

    /// The drag ends (see [`ModelView::release`]).
    pub fn model_release(&self, now: f64) {
        self.shared.model_dragging.store(false, Ordering::SeqCst);
        self.with_model(|m| m.release(now));
    }

    /// Zooms by wheel notches towards the pointer (see [`ModelView::zoom_steps`]).
    pub fn model_zoom_steps(&self, steps: f64, pointer: (f64, f64), viewport: (f64, f64)) {
        self.with_model(|m| m.zoom_steps(steps, pointer, viewport));
    }

    /// Zooms by a pinch factor towards the pointer (see [`ModelView::zoom_factor`]).
    pub fn model_zoom_factor(&self, factor: f64, pointer: (f64, f64), viewport: (f64, f64)) {
        self.with_model(|m| m.zoom_factor(factor, pointer, viewport));
    }

    /// Turns by key steps (see [`ModelView::key_orbit`]).
    pub fn model_key_orbit(&self, dyaw_steps: f64, dpitch_steps: f64) {
        self.with_model(|m| m.key_orbit(dyaw_steps, dpitch_steps));
    }

    /// Back to the fitted view, animated.
    pub fn model_reset(&self) {
        self.with_model(ModelView::reset);
    }

    pub fn model_set_wireframe(&self, on: bool) {
        self.with_model(|m| m.set_wireframe(on));
    }

    pub fn model_set_auto_rotate(&self, on: bool) {
        self.with_model(|m| m.set_auto_rotate(on));
    }

    /// Switches a layer of the look of the open model and remembers the choice for the models
    /// opened after it (while the app runs). Does nothing when the file does not have the layer.
    pub fn model_toggle_layer(&self, layer: ModelLayer) {
        let Some(model) = self.model() else {
            return;
        };
        if let Some(chosen) = model.toggle_layer(layer) {
            *lock(&self.shared.model_layers) = chosen;
            self.shared.repaint();
        }
    }

    /// The switches of the open model, `None` when none is open.
    pub fn model_state(&self) -> Option<ModelViewState> {
        self.model().map(|m| m.state())
    }

    /// Advances the animations of the open model and says whether to draw it again (see
    /// [`ModelView::tick`]); `false` when none is open.
    pub fn model_tick(&self, now: f64) -> bool {
        self.model().is_some_and(|m| m.tick(now))
    }

    /// Whether the open model needs more ticks soon (see [`ModelView::is_animating`]).
    pub fn model_is_animating(&self) -> bool {
        self.model().is_some_and(|m| m.is_animating())
    }

    /// What a renderer needs to draw the open model (see [`ModelView::frame`]); `None` when none is open.
    pub fn model_frame(&self, width: f64, height: f64, depth: DepthRange) -> Option<ModelFrame> {
        self.model().map(|m| m.frame(width, height, depth))
    }
}

#[cfg(test)]
mod tests;
