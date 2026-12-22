//! 360 state of the loaded file: Insta360 files, the view, the horizon track and its loader.

use super::*;

/// The Insta360 part of the current file's state.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct InstaFile {
    /// Both lenses go through a filter graph: the audio track is fixed and the other file's tracks are hidden.
    pub(super) merged: bool,
    /// Audio track to use when no preference picks one.
    pub(super) default_audio: Option<i64>,
    /// A GoPro MAX cubemap: the projection is known from the plan.
    pub(super) eac: Option<crate::video360::gopro::EacLayout>,
    pub(super) missing_twin: bool,
    pub(super) missing_lens: bool,
    /// Size of the merged picture.
    pub(super) size: Option<(u32, u32)>,
}

impl InstaFile {
    /// The state after a load attempt: the new file's when it loaded, else the previous one's.
    pub(super) fn after_load(previous: InstaFile, new: InstaFile, loaded: bool) -> InstaFile {
        if loaded { new } else { previous }
    }

    pub(super) fn from_plan(plan: Option<&insta360_open::OpenPlan>) -> InstaFile {
        plan.map_or_else(InstaFile::default, |p| InstaFile {
            merged: p.merged,
            default_audio: p.default_audio,
            eac: p.eac,
            missing_twin: p.missing_twin,
            missing_lens: p.missing_lens,
            size: p.merged_size,
        })
    }
}

/// State of the 360 degree mode (see [`crate::video360::view360`]).
pub(super) struct V360 {
    /// Manual choice for the current file (cleared when another file is loaded).
    pub(super) override_: Option<ProjectionOverride>,
    /// Spherical metadata of the current file.
    pub(super) detected: Option<Projection>,
    /// The current file is a picture: it opens as a sphere by itself only when it covers one
    /// ([`Projection::covers_sphere`]); a narrower panorama opens flat and keeps its metadata for
    /// the user's "On".
    pub(super) picture: bool,
    /// Which of [`REDRAW_SLOPES`] mpv has.
    pub(super) redraw_slope: usize,
    /// What is in effect: the override, else the metadata, else flat.
    pub(super) projection: Projection,
    pub(super) view: ViewState,
    /// The shader is on and the video options are overridden.
    pub(super) active: bool,
    /// mpv options replaced by the 360 mode, restored when it ends.
    pub(super) saved: Vec<(&'static str, String)>,
    /// Level dual-fisheye pictures with the camera's motion data ([`Settings::level_horizon`]).
    pub(super) level: bool,
    /// The continuous level of the current file ([`crate::video360::horizon`]), tagged with the file
    /// generation it was built for: a track of an earlier file is never applied.
    pub(super) track: Option<(u64, Arc<UpTrack>)>,
    /// The level from the track at the playback time last followed (it replaces the fixed level of
    /// the projection while it is set).
    pub(super) dynamic: Option<Rotation>,
}

/// Two values of `sigmoid-slope` nobody can tell apart (the first is mpv's default); see
/// [`Shared::push_view_options`].
const REDRAW_SLOPES: [&str; 2] = ["6.5", "6.500001"];

/// The continuous level is pushed to mpv only when it turned by more than this, degrees.
const LEVEL_PUSH_DEGREES: f64 = 0.05;

impl V360 {
    /// The projection as the shader shows it: with the level from the track when there is one.
    pub(super) fn shown(&self) -> Projection {
        let mut p = self.projection;
        if let (Some(level), Some(lenses)) = (self.dynamic, p.lenses.as_mut()) {
            lenses.level = Some(level);
        }
        p
    }

    /// The `glsl-shader-opts` of the current view.
    pub(super) fn opts(&self) -> String {
        shader_opts(&self.view, &self.shown(), self.level)
    }

    /// The level a host projecting the picture itself applies ([`Player::sphere_view`]): the one
    /// the shader options carry.
    pub(super) fn render_level(&self) -> Option<crate::video360::projection::Rotation> {
        crate::video360::view360::level_rotation(&self.shown(), self.level)
    }

    /// Follows the track to playback time `t` of the file `generation`: the level becomes the one
    /// of the track's up at `t` when it turned by more than [`LEVEL_PUSH_DEGREES`]. True when that
    /// changed what the shader shows (a levelled dual-fisheye picture on screen), so the view must
    /// be pushed. A track of another file, or no track, changes nothing.
    pub(super) fn follow_track(&mut self, generation: u64, t: f64) -> bool {
        let Some((built_for, track)) = &self.track else {
            return false;
        };
        if *built_for != generation || !t.is_finite() {
            return false;
        }
        let Some(level) = level_rotation(track.at(t)) else {
            return false;
        };
        if self
            .dynamic
            .is_some_and(|before| turn_degrees(&before, &level) < LEVEL_PUSH_DEGREES)
        {
            return false;
        }
        self.dynamic = Some(level);
        self.active && self.level && self.projection.kind == ProjectionKind::DualFisheye
    }

    /// What is in effect: the override, else the metadata, else flat.
    ///
    /// A camera file whose picture is not an equirectangular one (dual fisheye, GoPro MAX cubemap)
    /// keeps its detected projection when the user chooses "On" or "On (180)": reading those pictures
    /// as equirectangular only garbles them. "Off" still shows them flat. "On" for a file whose
    /// metadata is equirectangular uses that: its coverage, the place of the picture on the sphere
    /// and its pose; without metadata it is the full sphere. A picture that covers less than a
    /// sphere shows flat until the user chooses "On".
    pub(super) fn effective(&self) -> Projection {
        match (self.override_, self.detected) {
            (Some(ProjectionOverride::Flat), _) => ProjectionOverride::Flat.to_projection(),
            (Some(_), Some(d))
                if matches!(d.kind, ProjectionKind::DualFisheye | ProjectionKind::Eac) =>
            {
                d
            }
            (Some(ProjectionOverride::Equirectangular { stereo }), Some(d))
                if d.kind == ProjectionKind::Equirectangular =>
            {
                Projection {
                    stereo,
                    source: crate::video360::projection::ProjectionSource::Override,
                    ..d
                }
            }
            (Some(o), _) => o.to_projection(),
            (None, Some(d)) if !self.picture || d.covers_sphere() => d,
            (None, _) => Projection::flat(),
        }
    }

    /// The track built for file `generation` arrived while file `current` plays, at playback time
    /// `t`: it is kept and followed unless it belongs to another file. A file without a fixed level
    /// takes the track's level as its own (see [`V360::level_from_track`]).
    pub(super) fn adopt_track(
        &mut self,
        current: u64,
        generation: u64,
        track: Arc<UpTrack>,
        t: f64,
    ) -> Adopted {
        if current != generation {
            return Adopted::Stale;
        }
        self.track = Some((generation, track));
        self.follow_track(generation, t);
        if self.level_from_track() {
            Adopted::Levelled(Box::new(self.projection))
        } else {
            Adopted::Kept
        }
    }

    /// The file's spherical metadata, read when it loads. When the file already has a track (an
    /// LRV preview carries its original's), a dual fisheye without a fixed level takes the track's.
    pub(super) fn set_detected(&mut self, detected: Option<Projection>) {
        self.detected = detected;
        self.level_from_track();
    }

    /// Gives the detected dual fisheye the level from the track when it has no fixed level (its
    /// first seconds were not still), in the projection in effect too: the picture can then be
    /// levelled, and the listener must hear of it. True when it did.
    fn level_from_track(&mut self) -> bool {
        let Some(level) = self.dynamic else {
            return false;
        };
        let unlevelled = |p: &Projection| {
            p.kind == ProjectionKind::DualFisheye && p.lenses.is_some_and(|l| l.level.is_none())
        };
        if !self.detected.as_ref().is_some_and(unlevelled) {
            return false;
        }
        let shows_detected = self.override_.is_none();
        for p in [
            self.detected.as_mut(),
            shows_detected.then_some(&mut self.projection),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(l) = p.lenses.as_mut() {
                l.level = Some(level);
            }
        }
        true
    }
}

/// What became of a track that arrived ([`V360::adopt_track`]).
#[derive(Debug, PartialEq)]
pub(super) enum Adopted {
    /// Built for a file that no longer plays: nothing changed.
    Stale,
    /// Kept and followed.
    Kept,
    /// Kept, and the file, which had no fixed level, now has one: the projection to report.
    Levelled(Box<Projection>),
}

/// The angle of the turn from rotation `a` to rotation `b`, degrees.
pub(super) fn turn_degrees(a: &Rotation, b: &Rotation) -> f64 {
    // trace(a^T b) = 1 + 2 cos(angle)
    let trace: f64 = (0..3)
        .map(|i| (0..3).map(|k| a[k][i] * b[k][i]).sum::<f64>())
        .sum();
    ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
}

/// A thread building a continuous level ([`Shared::start_level_track`]).
pub(super) struct LevelLoader {
    /// Set when its file is no longer the one playing: it stops at its next check.
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Shared {
    /// Brings mpv in line with the effective projection (override, else metadata, else flat) and
    /// returns it. `keep_view`: the view stays where it is now (read under the same lock, so a turn
    /// made just before is not lost), else it restarts from the projection's initial direction.
    pub(super) fn apply_projection(&self, keep_view: bool) -> Projection {
        let _serial = lock(&self.v360_apply);
        let (projection, opts, was_active) = {
            let mut v = lock(&self.v360);
            let projection = v.effective();
            v.view = if keep_view {
                v.view.clamped()
            } else {
                ViewState::initial(&projection)
            };
            v.projection = projection;
            (projection, v.opts(), v.active)
        };
        if self.render_api {
            // The libmpv OpenGL render API uses mpv's old renderer, which rejects the shader's
            // `//!TYPE DYNAMIC float` parameters: the host projects the picture itself from
            // `Player::view`. The state is kept here (`active` lets the view setters work) and the
            // options a sphere needs (no forced aspect, zoom or pan) are applied and restored like
            // in the shader path.
            match (projection.is_360(), was_active) {
                (true, false) => {
                    self.on_enter_360_locked();
                    let saved = self.force_360_options();
                    let mut v = lock(&self.v360);
                    v.active = true;
                    v.saved = saved;
                }
                (false, true) => {
                    let saved = {
                        let mut v = lock(&self.v360);
                        v.active = false;
                        std::mem::take(&mut v.saved)
                    };
                    self.restore_360_options(&saved);
                    self.on_leave_360_locked();
                }
                _ => {}
            }
            return projection;
        }
        match (projection.is_360(), was_active) {
            (true, false) => {
                self.on_enter_360_locked();
                self.activate_360(&opts);
                if !lock(&self.v360).active {
                    self.on_leave_360_locked();
                }
            }
            (true, true) => self.push_view_options(&opts),
            (false, true) => {
                self.deactivate_360();
                self.on_leave_360_locked();
            }
            (false, false) => {}
        }
        if projection.is_unsupported() {
            log::info!(
                "{:?} projection is not supported; playing the picture as it is",
                projection.kind
            );
        }
        projection
    }

    /// Sets the mpv options a sphere needs and returns the values to restore afterwards.
    fn force_360_options(&self) -> Vec<(&'static str, String)> {
        let _options = lock(&self.still_options);
        let saved: Vec<(&'static str, String)> = FORCED_OPTIONS
            .iter()
            // Leaving 360 keeps "Fill screen" off until the next toggle.
            .filter(|(name, _)| *name != "panscan")
            .filter_map(|(name, _)| self.mpv.get_property_string(name).ok().map(|v| (*name, v)))
            .collect();
        for (name, value) in FORCED_OPTIONS {
            if let Err(e) = self.mpv.set_property_string(name, value) {
                log::warn!("cannot set {name}={value} for 360 video: {e}");
            }
        }
        saved
    }

    fn restore_360_options(&self, saved: &[(&'static str, String)]) {
        let _options = lock(&self.still_options);
        restore_options(&self.mpv, saved);
    }

    fn activate_360(&self, opts: &str) {
        let saved = self.force_360_options();
        // Parameters first, so the very first frame already has the right view.
        let result = self
            .mpv
            .set_property_string("glsl-shader-opts", opts)
            .and_then(|()| {
                self.edit_shader_list(|list| {
                    list.retain(|entry| *entry != self.shader_path);
                    // Last: the log conversion, when there is one, runs first.
                    list.push(self.shader_path.clone());
                })
            });
        match result {
            Ok(()) => {
                let mut v = lock(&self.v360);
                v.active = true;
                v.saved = saved;
            }
            Err(e) => {
                log::error!("cannot enable the 360 shader: {e}");
                self.restore_360_options(&saved);
            }
        }
    }

    fn deactivate_360(&self) {
        if let Err(e) =
            self.edit_shader_list(|list| list.retain(|entry| *entry != self.shader_path))
        {
            log::warn!("cannot remove the 360 shader: {e}");
        }
        let saved = {
            let mut v = lock(&self.v360);
            v.active = false;
            std::mem::take(&mut v.saved)
        };
        self.restore_360_options(&saved);
    }

    /// Gives mpv the options of the view on screen. Caller must hold `self.v360_apply`.
    ///
    /// While a still picture is shown mpv keeps the frame it has drawn and does not see that a
    /// shader parameter changed: the view would stay where it is. A renderer option that changes
    /// with it makes mpv draw the frame again. `sigmoid-slope` shapes only the upscaling, which the
    /// 360 shader does by itself, and moves by a millionth.
    fn push_view_options(&self, opts: &str) {
        if let Err(e) = self.mpv.set_property_string("glsl-shader-opts", opts) {
            log::warn!("cannot set the 360 view: {e}");
            return;
        }
        let slope = {
            let mut v = lock(&self.v360);
            if !v.picture {
                return;
            }
            v.redraw_slope = 1 - v.redraw_slope;
            REDRAW_SLOPES[v.redraw_slope]
        };
        if let Err(e) = self.mpv.set_property_string("sigmoid-slope", slope) {
            log::warn!("cannot draw the 360 picture again: {e}");
        }
    }

    /// Applies `f` to the view of a 360 video (clamped) and wakes the view thread. No-op otherwise.
    pub(super) fn update_view(&self, f: impl FnOnce(ViewState) -> ViewState) {
        {
            let mut v = lock(&self.v360);
            if !v.active {
                return;
            }
            let new = f(v.view).clamped();
            if new == v.view {
                return;
            }
            v.view = new;
        }
        *lock(&self.view_dirty) = true;
        self.view_cv.notify_one();
    }

    /// The view thread: pushes the latest view to mpv. mpv calls may wait for the video output, which
    /// is why they are not made by the callers; updates that arrive meanwhile coalesce into one.
    pub(super) fn run_view(self: Arc<Self>) {
        while !self.stop.load(Ordering::SeqCst) {
            {
                let mut d = lock(&self.view_dirty);
                while !*d && !self.stop.load(Ordering::SeqCst) {
                    d = self
                        .view_cv
                        .wait_timeout(d, Duration::from_millis(500))
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                *d = false;
            }
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            let _serial = lock(&self.v360_apply);
            if !self.render_api {
                let opts = {
                    let v = lock(&self.v360);
                    v.active.then(|| v.opts())
                };
                if let Some(opts) = opts {
                    self.push_view_options(&opts);
                }
            }
            self.apply_image_props_locked();
        }
    }

    /// Starts building the up track a loaded file asked for ([`FileCtx::level_request`]) on its
    /// own thread: it reads the whole motion record, which must not hold up the events. One loader
    /// works at a time: the new one waits for the one before it, which was cancelled when its file
    /// stopped playing, to finish.
    pub(super) fn start_level_track(self: &Arc<Self>) {
        let Some((generation, path)) = lock(&self.file).level_request.take() else {
            return;
        };
        let mut slot = lock(&self.level_loader);
        let previous = slot.take();
        if let Some(p) = &previous {
            p.cancel.store(true, Ordering::SeqCst);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let me = Arc::downgrade(self);
        let flag = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("lanterna-level-track".into())
            .spawn(move || {
                if let Some(p) = previous {
                    let _ = p.thread.join();
                }
                let started = Instant::now();
                let cancelled = || flag.load(Ordering::SeqCst);
                let track = catch_unwind(AssertUnwindSafe(|| {
                    projection::level_track(&path, &cancelled)
                }))
                .unwrap_or(None);
                match (track, me.upgrade()) {
                    (Some(track), Some(s)) => {
                        log::info!(
                            "continuous level of {} built in {:?} ({:.1} s)",
                            path.display(),
                            started.elapsed(),
                            track.end() - track.start()
                        );
                        s.store_track(generation, Arc::new(track));
                    }
                    (None, _) if cancelled() => {
                        log::info!("continuous level of {} cancelled", path.display())
                    }
                    (None, _) => log::info!("no continuous level for {}", path.display()),
                    _ => {}
                }
            });
        match spawned {
            Ok(thread) => *slot = Some(LevelLoader { cancel, thread }),
            Err(e) => log::warn!("cannot start the continuous level: {e}"),
        }
    }

    /// Stops the continuous level being built (another file loads, or the player stops); the
    /// thread ends at its next check and is joined by the next loader.
    pub(super) fn cancel_level_track(&self) {
        if let Some(l) = lock(&self.level_loader).as_ref() {
            l.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The up track of the file `generation` is ready: it replaces the fixed level from the
    /// current position on, unless another file was loaded meanwhile. When the file had no fixed
    /// level, the listener hears of the projection again, which now can be levelled.
    pub(super) fn store_track(&self, generation: u64, track: Arc<UpTrack>) {
        let adopted = {
            let f = lock(&self.file);
            let position = lock(&self.state).position;
            lock(&self.v360).adopt_track(f.generation, generation, track, position)
        };
        if adopted == Adopted::Stale {
            return;
        }
        *lock(&self.view_dirty) = true;
        self.view_cv.notify_one();
        if let Adopted::Levelled(p) = adopted {
            *lock(&self.projection_notice) = Some((generation, *p));
            *lock(&self.wake) = true;
            self.wake_cv.notify_one();
        }
        self.repaint();
    }

    /// The time hook of the continuous level: follows the track to playback time `t` of the file
    /// `generation` and wakes the view thread when the level moved.
    pub(super) fn follow_level(&self, generation: u64, t: f64) {
        if lock(&self.v360).follow_track(generation, t) {
            *lock(&self.view_dirty) = true;
            self.view_cv.notify_one();
            self.repaint();
        }
    }
}
