//! The workers of the photo editor: one reads the picture once for the analysis, one saves. They hold
//! the player only weakly and hand over their results as notices for the event thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use super::super::*;
use super::EditResult;
use super::folder::Folder;
use super::session::{Notice, Reduced, Saving};
use crate::engine::mpv::MpvLib;
use crate::image::edit::Adjustments;
use crate::image::rotate_file::FileIdentity;
use crate::image::save::{self, EditError, Mode, SaveRequest, Saved};

/// How long ending the player waits for a save, and then for a cancelled one to stop.
const QUIT_WAIT: Duration = Duration::from_secs(5);
const CANCEL_WAIT: Duration = Duration::from_secs(3);

fn panicked() -> EditError {
    EditError::Failed(CoreError::Io("the photo editor panicked".into()))
}

/// Reads the picture of file `generation` and keeps a reduced one.
pub(super) struct Reading {
    pub(super) generation: u64,
    pub(super) path: PathBuf,
    pub(super) cancel: Arc<AtomicBool>,
}

/// One save.
pub(super) struct Job {
    pub(super) generation: u64,
    pub(super) path: PathBuf,
    pub(super) adjustments: Adjustments,
    /// Set for an overwrite: what the file must still be.
    pub(super) expected: Option<FileIdentity>,
    /// Set for a copy in a file the user chose.
    pub(super) chosen: Option<PathBuf>,
    /// The original kept before an earlier overwrite.
    pub(super) backup: Option<PathBuf>,
    pub(super) folder: Arc<Folder>,
}

/// Where the workers find what they read with.
struct Tools {
    player: Weak<Shared>,
    cache: PathBuf,
    lib: Arc<MpvLib>,
}

impl Tools {
    fn of(shared: &Arc<Shared>) -> Self {
        Self {
            player: Arc::downgrade(shared),
            cache: shared.cache_dir.join("images"),
            lib: Arc::clone(shared.mpv.lib()),
        }
    }
}

impl Job {
    /// Saves, keeping the original first when it is about to be replaced; and where it is kept.
    fn run(&self, tools: &Tools, cancel: &AtomicBool) -> EditResult<(Saved, Option<PathBuf>)> {
        let mut backup = self.backup.clone();
        let mode = match self.expected {
            None => match &self.chosen {
                Some(target) => Mode::Chosen { target },
                None => Mode::Copy,
            },
            Some(expected) => {
                if backup.is_none() {
                    let mut kept = self.folder.file("original");
                    if let Some(extension) = self.path.extension() {
                        kept.set_extension(extension);
                    }
                    std::fs::copy(&self.path, &kept)?;
                    if FileIdentity::of(&self.path).ok() != Some(expected) {
                        return Err(EditError::Changed);
                    }
                    backup = Some(kept);
                }
                Mode::Overwrite { expected }
            }
        };
        let saved = save::save(
            &SaveRequest {
                source: &self.path,
                original: backup.as_deref(),
                adjustments: &self.adjustments,
                mode,
                cache_dir: &tools.cache,
                mpv: Some(&tools.lib),
            },
            cancel,
        )?;
        Ok((saved, backup))
    }
}

impl Shared {
    pub(super) fn spawn_edit_reading(self: &Arc<Self>, reading: Reading) {
        let tools = Tools::of(self);
        let (generation, cancel) = (reading.generation, Arc::clone(&reading.cancel));
        let spawned = std::thread::Builder::new()
            .name("lanterna-edit-read".into())
            .spawn(move || {
                let read = catch_unwind(AssertUnwindSafe(|| {
                    let (pixels, space) = save::read_picture(
                        &reading.path,
                        &tools.cache,
                        Some(&tools.lib),
                        &reading.cancel,
                    )?;
                    Reduced::new(&pixels, space).ok_or_else(panicked)
                }))
                .unwrap_or_else(|_| Err(panicked()));
                if !cancel.load(Ordering::Relaxed)
                    && let Some(s) = tools.player.upgrade()
                {
                    s.edit_read(generation, read);
                }
            });
        if let Err(e) = spawned {
            self.edit_read(generation, Err(CoreError::from(e).into()));
        }
    }

    fn edit_read(&self, generation: u64, read: EditResult<Reduced>) {
        {
            let mut slot = lock(&self.edit);
            let Some(session) = slot.of(generation) else {
                return;
            };
            let (reduced, told) = match read {
                Ok(reduced) => (Ok(Arc::new(reduced)), Ok(())),
                Err(e) => {
                    log::warn!("cannot read the picture to edit: {e}");
                    (Err(()), Err(e))
                }
            };
            session.analysed(reduced);
            slot.notices.push(Notice::Ready(told));
        }
        // The colour space and the exact size are known now.
        self.edit_changed(false);
        self.wake_events();
    }

    /// Starts `job` on its worker; an error when a save runs already.
    pub(super) fn spawn_edit_save(self: &Arc<Self>, job: Job) -> EditResult<()> {
        let tools = Tools::of(self);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let mut slot = lock(&self.edit);
        if slot.saving.is_some() {
            return Err(CoreError::InvalidArgument("a save is running".into()).into());
        }
        let thread = std::thread::Builder::new()
            .name("lanterna-edit-save".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| job.run(&tools, &flag)))
                    .unwrap_or_else(|_| Err(panicked()));
                if let Some(s) = tools.player.upgrade() {
                    s.edit_saved(job, result);
                }
            })
            .map_err(CoreError::from)?;
        // The worker takes this lock to say it is done, so it finds itself here.
        slot.saving = Some(Saving {
            cancel,
            thread: Some(thread),
        });
        Ok(())
    }

    fn edit_saved(&self, job: Job, result: EditResult<(Saved, Option<PathBuf>)>) {
        let mut slot = lock(&self.edit);
        slot.saving = None;
        let over = job.expected.is_some();
        let told = result.map(|(saved, backup)| {
            match slot.of(job.generation) {
                Some(session) => {
                    session.was_saved(job.adjustments, &saved, over);
                    if over {
                        session.backup = backup;
                    }
                }
                None if over => slot.notices.push(Notice::Reload(job.generation, job.path)),
                None => {}
            }
            saved
        });
        if let Err(e) = &told {
            log::warn!("cannot save the edited picture: {e}");
        }
        slot.notices.push(Notice::Saved(told));
        drop(slot);
        self.wake_events();
    }

    /// The player ends: a save that runs is waited for, for a bounded time, then cancelled, so that
    /// no unfinished file stays. The session goes with its files.
    pub(in super::super) fn edit_drain(&self) {
        let running = {
            let mut slot = lock(&self.edit);
            slot.end(None);
            slot.saving
                .as_mut()
                .and_then(|s| Some((Arc::clone(&s.cancel), s.thread.take()?)))
        };
        if let Some((cancel, thread)) = running {
            let wait = |limit: Duration| {
                let until = Instant::now() + limit;
                while !thread.is_finished() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                }
                thread.is_finished()
            };
            if !wait(QUIT_WAIT) {
                cancel.store(true, Ordering::Relaxed);
                if !wait(CANCEL_WAIT) {
                    log::warn!("an edited picture is still being saved");
                }
            }
        }
        // mpv goes with the player: only the files are ours to remove.
        lock(&self.edit_installed).take();
    }
}
