//! Saving the turn of a photo in its file.
//!
//! The view turns at once and stays as it is: mpv keeps the picture it loaded, with the orientation
//! it was loaded with, and the file is changed behind it (`image::rotate_file`). So nothing made
//! later from the loaded file may take the orientation of the file again: the HDR rendering gets
//! `FileCtx::image`, which is not updated by a save. What does move are the offsets of the gain
//! map and of the clip of a motion photo, which `Shared::rotation_moved` shifts by the bytes the
//! save inserted.
//!
//! Only the net turn is written: after [`SAVE_DELAY`] without another turn, and at once when the
//! file is left or the player ends. A worker writes, one at a time; a turn made while it writes is
//! written after it. Only a plain JPEG, HEIC or TIFF file is saved (no converted picture, animation,
//! address or 360 view).

use std::sync::{Condvar, Mutex};

use super::*;
use crate::image::rotate_file::{FileIdentity, SaveError, Saved, compose, save_orientation};
use crate::image::{ImageFormat, MapPlace, format_of_path};

type SaveResult = std::result::Result<Saved, SaveError>;

/// How long a turn waits for another one before it is written.
pub(super) const SAVE_DELAY: Duration = Duration::from_millis(700);
/// How long ending the player waits for the saves of the pictures it turned.
const QUIT_WAIT: Duration = Duration::from_secs(5);
/// How long loading a file waits for a save of that same file.
const SETTLE_WAIT: Duration = Duration::from_secs(5);

/// A picture loaded from a file that can be saved, and what is known of the file.
#[derive(Debug, Clone)]
pub(super) struct SavedFile {
    pub(super) generation: u64,
    pub(super) path: PathBuf,
    /// The orientation the picture was loaded with: the one mpv applies, and the turns start there.
    pub(super) loaded: u8,
    /// The orientation the file says now.
    stored: u8,
    /// The file after the last save (or as it was read).
    identity: FileIdentity,
    /// Quarter turns clockwise the view holds on top of `loaded`.
    turns: u32,
    /// When the turn is written, if it is not yet.
    due: Option<Instant>,
    /// The last save failed: nothing is tried again until the next turn.
    gave_up: bool,
}

impl SavedFile {
    pub(super) fn new(generation: u64, path: PathBuf, loaded: u8, identity: FileIdentity) -> Self {
        Self {
            generation,
            path,
            loaded,
            stored: loaded,
            identity,
            turns: 0,
            due: None,
            gave_up: false,
        }
    }

    /// The orientation the file should say for the turn the view holds.
    fn target(&self) -> u8 {
        compose(self.loaded, self.turns)
    }

    fn wants(&self) -> bool {
        !self.gave_up && self.target() != self.stored
    }
}

/// What the saves of its turn made of a file.
#[derive(Debug, Clone, Copy)]
pub(super) struct Written {
    /// The quarter turns from the orientation it was loaded with to the one it says now.
    pub(super) turns: u32,
    pub(super) identity: FileIdentity,
}

/// One save for a worker.
#[derive(Debug, Clone)]
pub(super) struct Job {
    generation: u64,
    path: PathBuf,
    identity: FileIdentity,
    orientation: u8,
}

/// Where what is saved moved, for the offsets kept for the picture of `generation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shift {
    pub(super) generation: u64,
    pub(super) at: u64,
    pub(super) by: u64,
}

impl Shift {
    /// `offset` as the file has it after the save.
    pub(super) fn apply(&self, offset: u64) -> u64 {
        if offset >= self.at {
            offset + self.by
        } else {
            offset
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct RotationState {
    /// The files that may hold a turn not written yet; the one on screen is `screen`.
    files: Vec<SavedFile>,
    screen: u64,
    /// The generation of the file a worker is writing.
    running: Option<u64>,
    /// What the listener has not been told: whether a save was written.
    reports: Vec<bool>,
}

impl RotationState {
    /// The file on screen is `file` (none: not one that is saved). A file that was on screen goes on
    /// with its unwritten turn, which is due at once.
    pub(super) fn begin(&mut self, file: Option<SavedFile>) {
        self.screen = file.as_ref().map_or(0, |f| f.generation);
        let (screen, running) = (self.screen, self.running);
        self.files
            .retain(|f| f.wants() || running == Some(f.generation));
        self.files.retain(|f| f.generation != screen);
        self.files.extend(file);
    }

    /// The view of the picture of `generation` holds `turns` quarter turns. Returns whether a save
    /// is now waiting (the event thread must look at the clock).
    pub(super) fn turned(&mut self, generation: u64, turns: u32, now: Instant) -> bool {
        let Some(file) = self.files.iter_mut().find(|f| f.generation == generation) else {
            return false;
        };
        file.turns = turns % 4;
        file.gave_up = false;
        file.due = file.wants().then_some(now + SAVE_DELAY);
        file.due.is_some()
    }

    /// The save to start now, if there is one and no worker writes. `force`: every unwritten turn
    /// is due (the player ends).
    pub(super) fn next_job(&mut self, now: Instant, force: bool) -> Option<Job> {
        if self.running.is_some() {
            return None;
        }
        let screen = self.screen;
        let file = self.files.iter_mut().find(|f| {
            f.wants() && (force || f.generation != screen || f.due.is_some_and(|d| d <= now))
        })?;
        file.due = None;
        self.running = Some(file.generation);
        Some(Job {
            generation: file.generation,
            path: file.path.clone(),
            identity: file.identity,
            orientation: file.target(),
        })
    }

    /// Like [`Self::next_job`], for the unwritten turn of the file at `path`, wherever it is.
    fn job_for(&mut self, path: &Path) -> Option<Job> {
        if self.running.is_some() {
            return None;
        }
        let file = self
            .files
            .iter_mut()
            .find(|f| f.wants() && f.path == path)?;
        file.due = None;
        self.running = Some(file.generation);
        Some(Job {
            generation: file.generation,
            path: file.path.clone(),
            identity: file.identity,
            orientation: file.target(),
        })
    }

    /// When the next save falls due (a file that is left is due now).
    pub(super) fn next_due(&self, now: Instant) -> Option<Instant> {
        if self.running.is_some() {
            return None;
        }
        self.files
            .iter()
            .filter(|f| f.wants())
            .filter_map(|f| {
                if f.generation == self.screen {
                    f.due
                } else {
                    Some(now)
                }
            })
            .min()
    }

    fn written(&self, generation: u64) -> Option<Written> {
        let file = self.files.iter().find(|f| f.generation == generation)?;
        Some(Written {
            turns: (0..4).find(|t| compose(file.loaded, *t) == file.stored)?,
            identity: file.identity,
        })
    }

    fn busy_with(&self, path: &Path) -> bool {
        self.files
            .iter()
            .any(|f| f.path == path && (f.wants() || self.running == Some(f.generation)))
    }

    /// The save of `job` ended. Returns where bytes moved, for the offsets kept of that picture.
    pub(super) fn finish(&mut self, job: &Job, result: SaveResult, now: Instant) -> Option<Shift> {
        self.running = None;
        let screen = self.screen;
        let file = self
            .files
            .iter_mut()
            .find(|f| f.generation == job.generation);
        match result {
            Ok(saved) => {
                let mut shift = None;
                if let Some(file) = file {
                    file.stored = job.orientation;
                    file.identity = saved.identity;
                    // Another turn came while the worker wrote: it goes next.
                    file.due = (file.wants() && file.generation == screen).then_some(now);
                    shift = (saved.inserted > 0).then_some(Shift {
                        generation: file.generation,
                        at: saved.inserted_at,
                        by: saved.inserted,
                    });
                }
                if !saved.unchanged {
                    self.reports.push(true);
                }
                shift
            }
            Err(e) => {
                log::warn!("cannot save the turn of {}: {e}", job.path.display());
                if let Some(file) = file {
                    file.gave_up = true;
                    file.due = None;
                }
                self.reports.push(false);
                None
            }
        }
    }
}

/// The saves of the player, with the condition that tells when one ended.
#[derive(Default)]
pub(super) struct RotationSlot {
    pub(super) state: Mutex<RotationState>,
    ended: Condvar,
}

fn run(job: &Job) -> SaveResult {
    catch_unwind(AssertUnwindSafe(|| {
        save_orientation(&job.path, job.identity, job.orientation)
    }))
    .unwrap_or_else(|_| {
        Err(SaveError::Io(std::io::Error::other(
            "the save of the orientation panicked",
        )))
    })
}

impl Shared {
    /// A file loaded: the picture on screen is a file that can be saved, or not.
    pub(super) fn rotation_begin(&self, file: Option<SavedFile>) {
        lock(&self.rotation.state).begin(file);
        // What was on screen and is not now is written at once.
        self.wake_events();
    }

    /// Whether the picture at `path` may be one that can be saved, by its name: what is read before
    /// the load to tell a later change of the file.
    pub(super) fn savable_name(path: &Path) -> bool {
        matches!(
            format_of_path(path),
            Some(ImageFormat::Jpeg | ImageFormat::Heif | ImageFormat::Tiff)
        )
    }

    /// Whether the picture just loaded can be saved: a plain JPEG, HEIC or TIFF file, not a
    /// converted copy. A TIFF only under its own extension: a camera file is a TIFF inside.
    pub(super) fn savable_file(
        generation: u64,
        path: &Path,
        sniffed: Option<&crate::image::Sniffed>,
        identity: Option<FileIdentity>,
    ) -> Option<SavedFile> {
        let sniffed = sniffed.filter(|s| match s.format {
            ImageFormat::Jpeg | ImageFormat::Heif => !s.animated,
            ImageFormat::Tiff => !s.animated && format_of_path(path) == Some(ImageFormat::Tiff),
            _ => false,
        })?;
        Some(SavedFile::new(
            generation,
            path.to_path_buf(),
            sniffed.orientation,
            identity?,
        ))
    }

    /// What the file of the picture of `generation` says now, for the photo editor; `None` when it is
    /// not one that is saved.
    pub(super) fn rotation_written(&self, generation: u64) -> Option<Written> {
        lock(&self.rotation.state).written(generation)
    }

    /// The user's rotation of the picture on screen is now `degrees`.
    pub(super) fn rotation_turned(&self, degrees: u32) {
        let generation = {
            let f = lock(&self.file);
            if !f.loaded || !f.is_image() {
                return;
            }
            f.generation
        };
        if lock(&self.image_view).is_360 {
            return;
        }
        let waiting = lock(&self.rotation.state).turned(generation, degrees / 90, Instant::now());
        if waiting {
            self.wake_events();
        }
    }

    /// Event thread: starts the save that is due, and tells the listener what ended.
    pub(super) fn check_rotation_save(self: &Arc<Self>) {
        let (job, reports) = {
            let mut state = lock(&self.rotation.state);
            let job = state.next_job(Instant::now(), false);
            (job, std::mem::take(&mut state.reports))
        };
        for written in reports {
            self.call_listener("on_picture_rotation_saved", |l| {
                l.on_picture_rotation_saved(written);
            });
        }
        if let Some(job) = job {
            self.spawn_rotation_save(job);
        }
    }

    /// When the event thread must look at the saves again.
    pub(super) fn rotation_deadline(&self) -> Option<Instant> {
        lock(&self.rotation.state).next_due(Instant::now())
    }

    fn spawn_rotation_save(self: &Arc<Self>, job: Job) {
        let slot = Arc::clone(&self.rotation);
        let player = Arc::downgrade(self);
        let worker = job.clone();
        let spawned = std::thread::Builder::new()
            .name("lanterna-rotation-save".into())
            .spawn(move || {
                let result = run(&worker);
                let shift = slot.finished(&worker, result);
                if let Some(s) = player.upgrade() {
                    s.rotation_moved(shift);
                    s.wake_events();
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot save the turn of {}: {e}", job.path.display());
            self.rotation
                .finished(&job, Err(SaveError::Io(std::io::Error::other("no thread"))));
        }
    }

    /// The offsets the loaded picture keeps move with the bytes a save inserted.
    fn rotation_moved(&self, shift: Option<Shift>) {
        let Some(shift) = shift else { return };
        let mut f = lock(&self.file);
        if f.generation != shift.generation {
            return;
        }
        // The map of a HEIC is found by its item, which keeps its number.
        if let Some(map) = f.gain_map.as_mut()
            && let MapPlace::Jpeg { offset, .. } = &mut map.place
        {
            *offset = shift.apply(*offset);
        }
        if let Some(MotionSource::Embedded { offset, .. }) = f.motion.as_mut() {
            *offset = shift.apply(*offset);
        }
    }

    /// Before the picture at `path` is read to be loaded: a turn of it that is not written yet is
    /// written now (and one that is being written is waited for), so that the load shows it.
    pub(super) fn rotation_settle(&self, path: &Path) {
        let deadline = Instant::now() + SETTLE_WAIT;
        loop {
            let mut state = lock(&self.rotation.state);
            if !state.busy_with(path) {
                return;
            }
            if let Some(job) = state.job_for(path) {
                drop(state);
                let result = run(&job);
                let shift = self.rotation.finished(&job, result);
                self.rotation_moved(shift);
                continue;
            }
            // A worker is writing it.
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            drop(
                self.rotation
                    .ended
                    .wait_timeout(state, left)
                    .unwrap_or_else(|e| e.into_inner()),
            );
        }
    }

    /// The player ends: every unwritten turn is written and the worker is waited for, for a bounded
    /// time.
    pub(super) fn rotation_drain(self: &Arc<Self>) {
        let deadline = Instant::now() + QUIT_WAIT;
        loop {
            let mut state = lock(&self.rotation.state);
            if state.running.is_none() {
                match state.next_job(Instant::now(), true) {
                    Some(job) => {
                        drop(state);
                        self.spawn_rotation_save(job);
                        continue;
                    }
                    None => return,
                }
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                log::warn!("a turned picture is still being saved");
                return;
            };
            drop(
                self.rotation
                    .ended
                    .wait_timeout(state, left)
                    .unwrap_or_else(|e| e.into_inner()),
            );
        }
    }
}

impl RotationSlot {
    /// A worker ended its save.
    fn finished(&self, job: &Job, result: SaveResult) -> Option<Shift> {
        let shift = lock(&self.state).finish(job, result, Instant::now());
        self.ended.notify_all();
        shift
    }
}

#[cfg(test)]
mod tests;
