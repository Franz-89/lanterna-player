//! Opening a Blender file. With Blender installed the scene is made by Blender (seconds, up to
//! minutes for a heavy file), so the open does not wait for it on the caller's queue: the call returns
//! at once, the file that is open stays open and keeps playing, and one worker thread runs Blender and
//! loads its GLB. The worker loads the model only if nothing else was opened meanwhile; opening another
//! file, quitting or loading any other file stops Blender at once.
//!
//! A file Blender cannot make a model of (or none installed) opens as the starting mesh the file holds,
//! which the model loader reads without Blender.

use std::sync::atomic::{AtomicBool, Ordering};

use super::hand_over::HandOver;
use super::load::{LoadPlan, LoadedModel, loaded_model};
use super::*;
use crate::model3d::blender::{self, BlenderCommand, Job, Slot};
use crate::model3d::{ModelFormat, Scene, Warning};

/// A Blender file whose model Blender has to make.
pub(super) struct PendingBlend {
    command: BlenderCommand,
    slot: Slot,
}

/// The worker that runs Blender for the file being opened (one at a time).
pub(super) struct BlendJob {
    cancel: Arc<AtomicBool>,
    /// The model is being loaded: the load's own cancel of the job leaves it alone.
    loading: bool,
    /// The end of the file that plays came while the job ran and was held back.
    eof_held: bool,
}

/// How a Blender file opens.
enum Way {
    /// The model made earlier is in the cache.
    Cached(PathBuf, Slot),
    /// Blender has to make it.
    Convert(PendingBlend),
    /// Without Blender; `note` says why when "not installed" is not the reason.
    Reader { note: Option<Warning> },
}

impl Shared {
    /// The plan of a Blender file: its cached model, the background conversion, or `None` for the
    /// ordinary load of the starting mesh. The caller's thread reads the cache here, so only a file
    /// that must be converted costs nothing in time.
    pub(super) fn blend_plan(&self, path: &Path) -> Result<Option<LoadPlan>> {
        if !blender::is_blend_path(path) || address::from_path(path).is_some() {
            return Ok(None);
        }
        let file_size = std::fs::metadata(path).map_or(0, |m| m.len());
        match self.blend_way(path) {
            Way::Cached(glb, slot) => match self.load_cached(&glb, path, file_size) {
                Ok(model) => Ok(Some(LoadPlan::of_model(model))),
                Err(e) => {
                    // A damaged result is made again, and the file is not tried twice with Blender.
                    log::warn!("the converted model of {} is unusable: {e}", path.display());
                    slot.forget();
                    slot.note_failure("unusable result");
                    self.starting_mesh(path, Warning::BlenderFailed).map(Some)
                }
            },
            Way::Convert(pending) => Ok(Some(LoadPlan::of_blend(pending))),
            Way::Reader { note: Some(note) } => self.starting_mesh(path, note).map(Some),
            Way::Reader { note: None } => Ok(None),
        }
    }

    fn blend_way(&self, path: &Path) -> Way {
        let found = match &self.blender {
            Some(lookup) => lookup.find(),
            None => blender::installed(),
        };
        let Some(command) = found else {
            // A lookup of a test's own stands for another system.
            let note = (self.blender.is_none() && blender::sandboxed())
                .then_some(Warning::BlenderUnreachable);
            return Way::Reader { note };
        };
        let slot = match Slot::of(&self.cache_dir, path, &command) {
            Ok(slot) => slot,
            Err(e) => {
                log::warn!("cannot name the cache of {}: {e}", path.display());
                return Way::Reader { note: None };
            }
        };
        if let Some(glb) = slot.cached() {
            return Way::Cached(glb, slot);
        }
        if slot.known_to_fail() {
            return Way::Reader {
                note: Some(Warning::BlenderFailed),
            };
        }
        Way::Convert(PendingBlend { command, slot })
    }

    fn load_cached(&self, glb: &Path, source: &Path, file_size: u64) -> Result<LoadedModel> {
        let scene = scene_of_glb(glb)?;
        Ok(loaded_model(scene, file_size, *lock(&self.model_layers)))
            .inspect(|_| log::debug!("{} opens from {}", source.display(), glb.display()))
    }

    /// The starting mesh of the file, without Blender; `note` says why.
    fn starting_mesh(&self, path: &Path, note: Warning) -> Result<LoadPlan> {
        let file_size = std::fs::metadata(path).map_or(0, |m| m.len());
        let mut scene = crate::model3d::load(path)?;
        scene.warnings.push(note);
        Ok(LoadPlan::of_model(loaded_model(
            scene,
            file_size,
            *lock(&self.model_layers),
        )))
    }

    /// Stops the conversion that is under way, if any.
    pub(super) fn cancel_blend(&self) {
        let mut job = lock(&self.blend_job);
        if job.as_ref().is_some_and(|j| j.loading) {
            return;
        }
        if let Some(job) = job.take() {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Stops the conversion for an open that follows. What the job held back (the end of the file that
    /// plays, the slideshow) is carried until that open has opened its file or failed.
    pub(super) fn cancel_blend_for_open(&self) {
        let mut job = lock(&self.blend_job);
        if job.as_ref().is_some_and(|j| j.loading) {
            return;
        }
        if let Some(job) = job.take() {
            job.cancel.store(true, Ordering::SeqCst);
            let mut carry = lock(&self.blend_carry);
            *carry = Some(carry.unwrap_or(false) || job.eof_held);
        }
    }

    /// The open that cancelled a job failed: gives back what the job held back, once.
    pub(super) fn release_carried(&self) {
        let Some(eof_held) = lock(&self.blend_carry).take() else {
            return;
        };
        if self.stop.load(Ordering::SeqCst) || self.blend_preparing() {
            return;
        }
        self.give_back_held(eof_held);
    }

    /// The slideshow counts its interval again and the end of the file that was held back is told.
    fn give_back_held(&self, eof_held: bool) {
        {
            let mut ss = lock(&self.slideshow);
            if ss.is_running() {
                ss.shown(Instant::now(), Duration::ZERO);
            }
        }
        self.wake_events();
        if eof_held && !self.blend_preparing() {
            if lock(&self.slideshow).is_running() && self.slideshow_step() {
                return;
            }
            self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Eof));
        }
    }

    /// The worker is about to load the model: true if the job is still the current one and not
    /// cancelled. From here on the job stays marked as running until the load is over.
    fn begin_loading(&self, cancel: &Arc<AtomicBool>) -> bool {
        let mut job = lock(&self.blend_job);
        match job.as_mut() {
            Some(j) if Arc::ptr_eq(&j.cancel, cancel) && !cancel.load(Ordering::SeqCst) => {
                j.loading = true;
                true
            }
            _ => false,
        }
    }

    /// The end of the file that plays comes while a Blender file is prepared: true if it must be held
    /// back (it is told when the job ends without a model).
    pub(super) fn hold_end_of_file_for_blend(&self) -> bool {
        match lock(&self.blend_job).as_mut() {
            Some(job) => {
                job.eof_held = true;
                true
            }
            None => false,
        }
    }

    /// Whether a Blender file is being made ready. Nothing may open another file meanwhile on its own
    /// (the end of the file that plays, the slideshow): that would stop Blender.
    pub(super) fn blend_preparing(&self) -> bool {
        lock(&self.blend_job).is_some()
    }

    /// The conversion `cancel` belongs to is over, `opened` tells whether its model is now the open file.
    /// The listener hears that the waiting is over unless a newer conversion has taken its place (it
    /// ends the waiting itself). Told under the lock of the job (the listener must not call back into
    /// the player), so a `false` of the old one can never come after the `true` of the new one.
    /// An ending without a model that nothing else overtook gives the slideshow its interval again and
    /// tells the end of the file that was held back.
    pub(super) fn end_blend_job(&self, cancel: &Arc<AtomicBool>, opened: bool) {
        let mut eof_held = false;
        let mut give_back = false;
        {
            let mut job = lock(&self.blend_job);
            let current = job.as_ref().is_some_and(|j| Arc::ptr_eq(&j.cancel, cancel));
            if current {
                eof_held = job.as_ref().is_some_and(|j| j.eof_held);
                *job = None;
                give_back = !opened && !self.stop.load(Ordering::SeqCst);
            }
            if current || job.is_none() {
                self.call_listener("on_file_preparing", |l| l.on_file_preparing(false));
            }
        }
        if give_back {
            self.give_back_held(eof_held);
        }
    }

    /// Starts the background open of `path` and returns: the file that is open stays the open file
    /// until the model is ready. Under the `file` lock, which is held only for this.
    pub(super) fn defer_blend(
        &self,
        f: &mut FileCtx,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        pending: PendingBlend,
    ) -> Result<()> {
        let Some(weak) = self.me.get().cloned() else {
            return Err(CoreError::Shutdown);
        };
        self.cancel_blend_for_open();
        // What the job this one replaces held back is held by this one now.
        let carried = lock(&self.blend_carry).take();
        let cancel = Arc::new(AtomicBool::new(false));
        let opens = f.opens;
        let path = path.to_path_buf();
        let worker_cancel = Arc::clone(&cancel);
        // A model is no file for a TV: the hand-over does not wait for it (it would stay `Opening`
        // if the open were refused).
        {
            let mut hand_over = lock(&self.hand_over);
            if *hand_over == HandOver::Opening {
                *hand_over = HandOver::No;
            }
        }
        // The slideshow waits for the model (its timer counts again only if the open is refused).
        lock(&self.slideshow).hold();
        // Set before the worker exists, still under the `file` lock: a cancel cannot come between, and
        // the worker's end is told after the start.
        {
            let mut job = lock(&self.blend_job);
            *job = Some(BlendJob {
                cancel,
                loading: false,
                eof_held: carried.unwrap_or(false),
            });
            self.call_listener("on_file_preparing", |l| l.on_file_preparing(true));
        }
        let spawned = std::thread::Builder::new()
            .name("lanterna-blender".into())
            .spawn(move || {
                // Told however the worker ends, a panic included.
                let mut end = JobEnd {
                    weak: weak.clone(),
                    cancel: Arc::clone(&worker_cancel),
                    opened: false,
                };
                // The player is held only once the model is made: Blender can run for minutes.
                let started = Instant::now();
                let made = make_scene(&path, &pending, &worker_cancel);
                if let Some(shared) = weak.upgrade() {
                    end.opened =
                        shared.blend_done(&path, playlist, made, &worker_cancel, opens, started);
                }
                // `end` is dropped here: the job ends after the load, however it went.
            });
        if let Err(e) = spawned {
            if let Some(job) = lock(&self.blend_job).take() {
                self.call_listener("on_file_preparing", |l| l.on_file_preparing(false));
                job.cancel.store(true, Ordering::SeqCst);
            }
            lock(&self.slideshow).shown(Instant::now(), Duration::ZERO);
            return Err(CoreError::OpenRefused(format!(
                "cannot start the conversion: {e}"
            )));
        }
        Ok(())
    }

    fn blend_done(
        &self,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        made: Result<(Scene, u64)>,
        cancel: &Arc<AtomicBool>,
        opens: u64,
        started: Instant,
    ) -> bool {
        // The job stays marked as running until this returns (the drop of `JobEnd`): nothing opens
        // another file on its own meanwhile. Returns whether the model is the open file.
        let (scene, file_size) = match made {
            Ok(made) => made,
            Err(CoreError::Cancelled) => return false,
            Err(e) => {
                log::warn!("cannot open {}: {e}", path.display());
                if !cancel.load(Ordering::SeqCst) && !self.stop.load(Ordering::SeqCst) {
                    self.blend_refused(path, &e, playlist.is_none(), opens);
                }
                return false;
            }
        };
        log::info!(
            "{} was prepared in {:.1} s",
            path.display(),
            started.elapsed().as_secs_f64()
        );
        let model = loaded_model(scene, file_size, *lock(&self.model_layers));
        let loaded = {
            let mut f = lock(&self.file);
            if f.opens != opens || self.stop.load(Ordering::SeqCst) || !self.begin_loading(cancel) {
                log::info!("another file was opened before {}", path.display());
                return false;
            }
            f.rendering_waiting = None;
            self.stop_motion_locked(&mut f);
            self.load_model(&mut f, path, playlist, model)
        };
        self.flush_resume();
        if let Err(e) = loaded {
            log::warn!("cannot open {}: {e}", path.display());
            self.call_listener("on_model_refused", |l| l.on_model_refused(None));
            return false;
        }
        true
    }

    /// The file cannot be opened, and it was not given up on meanwhile. The file that was open stays and the
    /// playlist stays where the step put it, as for any file that cannot be opened (the next step goes
    /// past it). A file chosen in a step (`stepped`) that gives way to the next one of a selection does
    /// so, as in a step that fails at once. A running slideshow counts its interval again.
    fn blend_refused(&self, path: &Path, e: &CoreError, stepped: bool, opens: u64) {
        if stepped && lock(&self.file).opens == opens && self.open_after_failed() {
            let message = format!("cannot open {}: {e}", path.display());
            self.call_listener("on_file_skipped", |l| l.on_file_skipped(message));
            {
                let mut ss = lock(&self.slideshow);
                if ss.is_running() {
                    ss.shown(Instant::now(), Duration::ZERO);
                }
            }
            self.wake_events();
            return;
        }
        let feature = e.unsupported_model_feature().map(str::to_string);
        self.call_listener("on_model_refused", |l| l.on_model_refused(feature));
    }
}

/// Ends the job of the worker when the worker is over, after the load or a panic.
struct JobEnd {
    weak: std::sync::Weak<Shared>,
    cancel: Arc<AtomicBool>,
    /// The model is the open file.
    opened: bool,
}

impl Drop for JobEnd {
    fn drop(&mut self) {
        if let Some(shared) = self.weak.upgrade() {
            shared.end_blend_job(&self.cancel, self.opened);
        }
    }
}

/// The scene of the Blender file `path` and the size of the file: what Blender made of it, else its
/// starting mesh (with the note that Blender could not, when it was tried).
fn make_scene(path: &Path, pending: &PendingBlend, cancel: &AtomicBool) -> Result<(Scene, u64)> {
    let file_size = std::fs::metadata(path)?.len();
    let ours = |note: Option<Warning>| -> Result<(Scene, u64)> {
        let mut scene = crate::model3d::load(path)?;
        scene.warnings.extend(note);
        Ok((scene, file_size))
    };
    if file_size > blender::INPUT_LIMIT {
        return ours(None);
    }
    // A file that names a network path is not given to Blender: Windows would contact the server.
    let bytes = std::fs::read(path)?;
    if blender::names_network_paths(path, &bytes) {
        log::info!(
            "{} names a network path: not given to Blender",
            path.display()
        );
        return ours(Some(Warning::BlendNetworkPaths));
    }
    drop(bytes);
    let job = Job {
        blender: &pending.command,
        source: path,
        slot: &pending.slot,
        cancel,
        timeout: blender::TIME_LIMIT,
        output_limit: blender::OUTPUT_LIMIT,
        memory_limit: blender::memory_limit(),
    };
    let glb = match blender::convert(&job).map_err(CoreError::from) {
        Ok(glb) => glb,
        Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
        Err(e) => {
            // `convert` remembers the failures that are about the file.
            log::warn!("Blender could not convert {}: {e}", path.display());
            return ours(Some(Warning::BlenderFailed));
        }
    };
    match scene_of_glb(&glb) {
        Ok(scene) => Ok((scene, file_size)),
        Err(e) => {
            log::warn!(
                "the model Blender wrote for {} is unusable: {e}",
                path.display()
            );
            pending.slot.forget();
            pending.slot.note_failure("unusable result");
            ours(Some(Warning::BlenderFailed))
        }
    }
}

/// The scene a GLB that Blender wrote holds, as the scene of the Blender file.
fn scene_of_glb(glb: &Path) -> Result<Scene> {
    let bytes = std::fs::read(glb)?;
    let mut scene = crate::model3d::load_bytes(&bytes, ModelFormat::Glb, None)?;
    scene.format = blender::scene_format();
    Ok(scene)
}
