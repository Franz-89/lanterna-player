//! Engine: installing and upgrading, with rollback of a failed swap.

use crate::Engine;
use crate::fs_ops::{Scratch, operation_lock, remove_dir, retry_busy};
use crate::ownership;
use crate::payload;
use crate::payload::Manifest;
use crate::registry;
use crate::registry::{INNO_KEY, Removal};
use crate::restart;
use crate::self_delete;
use crate::shortcut::Shortcut;
use crate::win::notify_associations;
use crate::win::random_id;
use crate::{
    COMMAND_FILE, InstallOptions, LINK, Layout, PLAYER, PROGRESS_INTERVAL, Progress, Swap,
    is_inside, keep_or_remove, restore_old, rolled_back, swap_error, with_rollback,
};
use std::path::Path;
use std::time::Instant;
use std::{fs, io};

impl Engine {
    pub fn install_silent(&self, data: &[u8], language: Option<&str>) -> io::Result<Manifest> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        let options = self.silent_options(language)?;
        log::info!(
            "Installer language: {}. Association language: {}.",
            options.install.language,
            options.association_language
        );
        let mut install = options.install;
        install.allow_downgrade |= self.allow_downgrade;
        self.install_locked(data, &install, false, &mut |_| {})
    }

    pub fn install(&self, data: &[u8], options: &InstallOptions) -> io::Result<Manifest> {
        self.install_with_progress(data, options, &mut |_| {})
    }

    pub fn install_with_progress(
        &self,
        data: &[u8],
        options: &InstallOptions,
        on_progress: &mut dyn FnMut(Progress),
    ) -> io::Result<Manifest> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.install_locked(data, options, false, on_progress)
    }

    pub(crate) fn install_interactive(
        &self,
        data: &[u8],
        options: &InstallOptions,
        on_progress: &mut dyn FnMut(Progress),
    ) -> io::Result<Manifest> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.install_locked(data, options, true, on_progress)
    }

    // An explicit player preference takes precedence over the installer's registry default.

    fn apply_auto_update_preference(&self, enabled: bool) -> io::Result<()> {
        if let Some(mut settings) = self.app_settings()?
            && settings
                .auto_update
                .is_some_and(|previous| previous != enabled)
        {
            settings.auto_update = Some(enabled);
            settings
                .save(&self.paths.settings_dir)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }

    pub(crate) fn check_cancelled(&self) -> io::Result<()> {
        if self.cancel.is_requested() {
            return Err(self.cancel.consume());
        }
        Ok(())
    }

    /// The point of no return: from here on a cancellation is refused. Fails when one was accepted first.
    pub(crate) fn commit(&self) -> io::Result<()> {
        if self.cancel.commit() {
            Ok(())
        } else {
            Err(self.cancel.consume())
        }
    }

    /// Closes a running Lanterna that uses the files the swap will replace. With `spare_command`,
    /// a command at work stops the setup before anything is closed. `on_progress` is called only
    /// before the swap; it must not panic.
    pub(crate) fn close_running_app(
        &self,
        layout: &Layout,
        spare_command: bool,
        on_progress: &mut dyn FnMut(Progress),
    ) -> io::Result<()> {
        let dir = &self.paths.install_dir;
        let files = match layout {
            Layout::Absent => return Ok(()),
            Layout::Whole => restart::replaceable_files(dir, None)?,
            Layout::Shared { known, .. } => restart::replaceable_files(dir, Some(known))?,
        };
        // Nothing outside the install folder is ever registered.
        if let Some(outside) = files
            .iter()
            .find(|file| !is_inside(file, dir).unwrap_or(false))
        {
            return Err(io::Error::other(format!(
                "{} is outside the install folder",
                outside.display()
            )));
        }
        restart::close_users(
            &files,
            &dir.join(PLAYER),
            spare_command,
            self.close_timeout,
            &mut || on_progress(Progress::ClosingApp),
            || self.check_cancelled(),
        )
    }

    fn install_locked(
        &self,
        data: &[u8],
        options: &InstallOptions,
        interactive: bool,
        on_progress: &mut dyn FnMut(Progress),
    ) -> io::Result<Manifest> {
        self.cancel.begin();
        // Before anything is renamed: the updater starts this process with the install folder as its
        // working folder, and that open handle would block the swap and the removal of the old files.
        self.leave_install_dir();
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        self.check_sandbox()?;
        let retire_inno = self.inno_uninstaller()?.is_some();
        self_delete::clean_stale(&self.paths.temp_dir, None);
        self.clean_stale_shortcut_stages();
        let stage = Scratch::new(parent, &format!("{name}.new-"))?;
        log::info!("Extracting to {}", stage.path().display());
        let mut last = None::<Instant>;
        let manifest = payload::extract_with(data, stage.path(), &mut |done, total| {
            self.check_cancelled()?;
            if done >= total || last.is_none_or(|time| time.elapsed() >= PROGRESS_INTERVAL) {
                last = Some(Instant::now());
                on_progress(Progress::Extract { done, total });
            }
            Ok(())
        })?;
        self.check_downgrade(&manifest.version, options.allow_downgrade)?;
        let files = ownership::write_manifest(stage.path(), &manifest)?;
        let layout = self.inspect_install_dir(&files)?;
        let start = Shortcut::prepare(self.paths.start_menu_dir.join(LINK), dir, true)?;
        let desktop = Shortcut::prepare(
            self.paths.desktop_dir.join(LINK),
            dir,
            options.desktop_shortcut,
        )?;

        self.check_cancelled()?;
        // Restart Manager can end a command half way and still fail, so that both its work and the
        // update are lost: Setup says that one is at work and closes nothing.
        self.close_running_app(&layout, true, on_progress)?;
        // The folder may have changed while the app was closing: what is ours is decided again.
        let layout = self.inspect_install_dir(&files)?;
        self.check_sandbox()?;
        // Last chance to cancel and the last progress event: the swap below cannot be interrupted,
        // and a callback that panicked after it would leave the old registrations behind.
        // The callback must not panic; a UI should only forward the event through a channel.
        self.commit()?;
        on_progress(Progress::Finishing);
        let previous = self.previous_install_dir();
        let swap = self.swap_in(layout, stage.path(), &files)?;
        // Whatever the swap did not move is leftover staging that the guard removes.
        drop(stage);

        let entries = registry::install_plan(dir, options, &manifest.version, manifest.size_kib());
        let finalize = || {
            if interactive {
                self.apply_auto_update_preference(options.auto_update)?;
            }
            Ok(())
        };
        if let Err((error, published_restored)) =
            self.publish(&entries, [&start, &desktop], finalize)
        {
            return Err(with_rollback(
                error,
                self.roll_back(swap) & published_restored,
            ));
        }
        if let Swap::Shared { old_known, .. } = &swap {
            ownership::prune_empty(dir, old_known);
        }

        for stale in registry::stale_values() {
            if let Err(error) = self.registry.remove(&stale) {
                log::warn!("Could not remove an outdated file association: {error}");
            }
        }
        if retire_inno && let Err(error) = self.registry.remove(&Removal::Tree(INNO_KEY.into())) {
            log::warn!("Could not remove the previous Inno Setup uninstall entry: {error}");
        }

        // Only now that nothing can fail any more, so a rolled back setup never leaves a trace.
        let command = files
            .iter()
            .any(|file| file.eq_ignore_ascii_case(COMMAND_FILE));
        self.update_user_path(command.then_some(dir.as_path()), previous.as_deref());

        self.clean_old();
        notify_associations(&self.registry);
        log::info!(
            "Installed Lanterna {} at {}",
            manifest.version,
            dir.display()
        );
        Ok(manifest)
    }

    /// Puts the staged files in place. A folder that is provably ours is swapped as a whole. A folder
    /// that holds anything else only has its known Lanterna files replaced.
    fn swap_in(&self, layout: Layout, stage: &Path, files: &[String]) -> io::Result<Swap> {
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        match layout {
            Layout::Absent | Layout::Whole => {
                let old = if matches!(layout, Layout::Whole) {
                    let from = parent.join(format!("{name}.old-{}", random_id()?));
                    // An antivirus scan or the search indexer may still hold the freshly closed
                    // folder for a moment: retry briefly instead of failing the update.
                    retry_busy(|| fs::rename(dir, &from))
                        .map_err(|error| with_rollback(swap_error(dir, error), true))?;
                    Some(from)
                } else {
                    None
                };
                if let Err(error) = retry_busy(|| fs::rename(stage, dir)) {
                    return Err(with_rollback(
                        swap_error(dir, error),
                        restore_old(dir, old.as_deref()),
                    ));
                }
                Ok(Swap::Whole { old })
            }
            Layout::Shared { known, owned } => {
                for rel in files {
                    let target = dir.join(rel);
                    ownership::check_ancestors(dir, &target)?;
                    if fs::symlink_metadata(&target).is_ok() && !owned.contains(rel) {
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            format!(
                                "{} already exists and is not part of Lanterna",
                                target.display()
                            ),
                        ));
                    }
                }
                let backup = parent.join(format!("{name}.old-{}", random_id()?));
                fs::create_dir(&backup)?;
                let failed = parent.join(format!("{name}.failed-{}", random_id()?));
                let retired = ownership::retire(dir, &backup, &known)
                    .map_err(|error| swap_error(dir, error))?;
                match ownership::place(stage, dir, files, &failed) {
                    Ok(placed) => Ok(Swap::Shared {
                        backup,
                        retired,
                        placed,
                        old_known: known,
                    }),
                    Err(error) => {
                        let restored = keep_or_remove(&retired, &backup) & rolled_back(&error);
                        let _ = remove_dir(&failed);
                        Err(with_rollback(swap_error(dir, error), restored))
                    }
                }
            }
        }
    }

    /// Undoes `swap_in` without ever deleting a half-published folder in place.
    fn roll_back(&self, swap: Swap) -> bool {
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        match swap {
            Swap::Whole { old } => {
                let failed = random_id().map(|id| parent.join(format!("{name}.failed-{id}")));
                match failed.and_then(|failed| fs::rename(dir, &failed).map(|()| failed)) {
                    Ok(failed) => {
                        let restored = restore_old(dir, old.as_deref());
                        if let Err(error) = remove_dir(&failed) {
                            log::warn!(
                                "Could not remove the failed installation {}: {error}",
                                failed.display()
                            );
                        }
                        restored
                    }
                    Err(error) => {
                        log::error!(
                            "Could not move the failed installation away from {}: {error}",
                            dir.display()
                        );
                        false
                    }
                }
            }
            Swap::Shared {
                backup,
                retired,
                placed,
                ..
            } => {
                let failed = random_id().map(|id| parent.join(format!("{name}.failed-{id}")));
                if let Ok(failed) = failed {
                    let restored = placed.rollback(&failed) & keep_or_remove(&retired, &backup);
                    let _ = remove_dir(&failed);
                    restored
                } else {
                    keep_or_remove(&retired, &backup);
                    false
                }
            }
        }
    }

    fn publish(
        &self,
        entries: &[registry::Entry],
        shortcuts: [&Shortcut; 2],
        finalize: impl FnOnce() -> io::Result<()>,
    ) -> Result<(), (io::Error, bool)> {
        for (index, shortcut) in shortcuts.iter().enumerate() {
            if let Err(error) = shortcut.apply() {
                let restored = shortcuts[..index]
                    .iter()
                    .rev()
                    .fold(true, |all, applied| applied.restore() & all);
                return Err((error, restored));
            }
        }
        if let Err((error, registry_restored)) = self.registry.register(entries, finalize) {
            let restored = shortcuts
                .into_iter()
                .rev()
                .fold(registry_restored, |all, shortcut| shortcut.restore() & all);
            return Err((error, restored));
        }
        Ok(())
    }
}
