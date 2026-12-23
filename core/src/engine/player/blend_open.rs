//! Opening a Blender file. With Blender installed the scene is made by Blender (seconds, up to
//! minutes for a heavy file), so the open does not wait for it on the caller's queue: the call returns
//! at once, the file that is open stays open and keeps playing, and one worker thread runs Blender and
//! loads its GLB. The worker loads the model only if nothing else was opened meanwhile; opening another
//! file, quitting or loading any other file stops Blender at once.
//!
//! A file Blender cannot make a model of (or none installed) opens as the starting mesh the file holds,
//! which the model loader reads without Blender.

use std::sync::atomic::{AtomicBool, Ordering};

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
}

/// How a Blender file opens.
enum Way {
    /// The model made earlier is in the cache.
    Cached(PathBuf, Slot),
    /// Blender has to make it.
    Convert(PendingBlend),
    /// Without Blender; `failed` says Blender was tried and could not.
    Reader { failed: bool },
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
                    self.starting_mesh(path, true).map(Some)
                }
            },
            Way::Convert(pending) => Ok(Some(LoadPlan::of_blend(pending))),
            Way::Reader { failed: true } => self.starting_mesh(path, true).map(Some),
            Way::Reader { failed: false } => Ok(None),
        }
    }

    fn blend_way(&self, path: &Path) -> Way {
        let found = match &self.blender {
            Some(lookup) => lookup.find(),
            None => blender::installed(),
        };
        let Some(command) = found else {
            return Way::Reader { failed: false };
        };
        let slot = match Slot::of(&self.cache_dir, path, &command) {
            Ok(slot) => slot,
            Err(e) => {
                log::warn!("cannot name the cache of {}: {e}", path.display());
                return Way::Reader { failed: false };
            }
        };
        if let Some(glb) = slot.cached() {
            return Way::Cached(glb, slot);
        }
        if slot.known_to_fail() {
            return Way::Reader { failed: true };
        }
        Way::Convert(PendingBlend { command, slot })
    }

    fn load_cached(&self, glb: &Path, source: &Path, file_size: u64) -> Result<LoadedModel> {
        let scene = scene_of_glb(glb)?;
        Ok(loaded_model(scene, file_size, *lock(&self.model_layers)))
            .inspect(|_| log::debug!("{} opens from {}", source.display(), glb.display()))
    }

    /// The starting mesh of the file, without Blender; `failed` adds the note that Blender could not.
    fn starting_mesh(&self, path: &Path, failed: bool) -> Result<LoadPlan> {
        let file_size = std::fs::metadata(path).map_or(0, |m| m.len());
        let mut scene = crate::model3d::load(path)?;
        if failed {
            scene.warnings.push(Warning::BlenderFailed);
        }
        Ok(LoadPlan::of_model(loaded_model(
            scene,
            file_size,
            *lock(&self.model_layers),
        )))
    }

    /// Stops the conversion that is under way, if any.
    pub(super) fn cancel_blend(&self) {
        if let Some(job) = lock(&self.blend_job).take() {
            job.cancel.store(true, Ordering::SeqCst);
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
        self.cancel_blend();
        let cancel = Arc::new(AtomicBool::new(false));
        let opens = f.opens;
        let path = path.to_path_buf();
        let worker_cancel = Arc::clone(&cancel);
        // Set before the worker exists, still under the `file` lock: a cancel cannot come between, and
        // the worker's end is told after the start.
        *lock(&self.blend_job) = Some(BlendJob { cancel });
        self.call_listener("on_file_preparing", |l| l.on_file_preparing(true));
        let spawned = std::thread::Builder::new()
            .name("lanterna-blender".into())
            .spawn(move || {
                // The player is held only once the model is made: Blender can run for minutes.
                let started = Instant::now();
                let made = make_scene(&path, &pending, &worker_cancel);
                if let Some(shared) = weak.upgrade() {
                    shared.blend_done(&path, playlist, made, &worker_cancel, opens, started);
                }
            });
        if let Err(e) = spawned {
            self.cancel_blend();
            self.call_listener("on_file_preparing", |l| l.on_file_preparing(false));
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
    ) {
        // The job is over from here: nothing of it can be cancelled any more.
        {
            let mut job = lock(&self.blend_job);
            if job.as_ref().is_some_and(|j| Arc::ptr_eq(&j.cancel, cancel)) {
                *job = None;
            }
        }
        self.call_listener("on_file_preparing", |l| l.on_file_preparing(false));
        let (scene, file_size) = match made {
            Ok(made) => made,
            Err(CoreError::Cancelled) => return,
            Err(e) => {
                log::warn!("cannot open {}: {e}", path.display());
                if !cancel.load(Ordering::SeqCst) && !self.stop.load(Ordering::SeqCst) {
                    let feature = e.unsupported_model_feature().map(str::to_string);
                    self.call_listener("on_model_refused", |l| l.on_model_refused(feature));
                }
                return;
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
            if cancel.load(Ordering::SeqCst) || f.opens != opens || self.stop.load(Ordering::SeqCst)
            {
                log::info!("another file was opened before {}", path.display());
                return;
            }
            f.rendering_waiting = None;
            self.stop_motion_locked(&mut f);
            self.load_model(&mut f, path, playlist, model)
        };
        self.flush_resume();
        if let Err(e) = loaded {
            log::warn!("cannot open {}: {e}", path.display());
            self.call_listener("on_model_refused", |l| l.on_model_refused(None));
        }
    }
}

/// The scene of the Blender file `path` and the size of the file: what Blender made of it, else its
/// starting mesh (with the note that Blender could not, when it was tried).
fn make_scene(path: &Path, pending: &PendingBlend, cancel: &AtomicBool) -> Result<(Scene, u64)> {
    let file_size = std::fs::metadata(path)?.len();
    let ours = |failed: bool| -> Result<(Scene, u64)> {
        let mut scene = crate::model3d::load(path)?;
        if failed {
            scene.warnings.push(Warning::BlenderFailed);
        }
        Ok((scene, file_size))
    };
    if file_size > blender::INPUT_LIMIT {
        return ours(false);
    }
    // A file that names a network path is not given to Blender: Windows would contact the server.
    let bytes = std::fs::read(path)?;
    if blender::names_network_paths(&bytes) {
        log::info!(
            "{} names a network path: not given to Blender",
            path.display()
        );
        return ours(false);
    }
    drop(bytes);
    let job = Job {
        blender: &pending.command,
        source: path,
        slot: &pending.slot,
        cancel,
        timeout: blender::TIME_LIMIT,
        output_limit: blender::OUTPUT_LIMIT,
    };
    let glb = match blender::convert(&job).map_err(CoreError::from) {
        Ok(glb) => glb,
        Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
        Err(e) => {
            log::warn!("Blender could not convert {}: {e}", path.display());
            pending.slot.note_failure(&e.to_string());
            return ours(true);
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
            ours(true)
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
