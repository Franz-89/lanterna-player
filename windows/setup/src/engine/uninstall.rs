//! Engine: uninstalling, leftovers cleanup and the install location.

use crate::Engine;
use crate::fs_ops;
use crate::fs_ops::{directory_exists, missing_ok, operation_lock, remove_dir};
use crate::ownership;
use crate::ownership::Owned;
use crate::registry;
use crate::registry::{INNO_KEY, UNINSTALL_KEY, Value};
use crate::self_delete;
use crate::win::notify_associations;
use crate::win::random_id;
use crate::{
    CLEAN_PATIENCE, CLEAN_RETRY, LINK, Layout, PLAYER, Progress, Removed, UNINSTALLER,
    UninstallOptions, keep_or_remove, leftovers, path_key, restore_old, swap_error,
};
use std::ffi::OsString;
use std::path::Path;
use std::time::Instant;
use std::{fs, io};

impl Engine {
    pub fn uninstall(&self, options: UninstallOptions) -> io::Result<()> {
        self.uninstall_with_progress(options, &mut |_| {})
    }

    pub fn uninstall_with_progress(
        &self,
        options: UninstallOptions,
        on_progress: &mut dyn FnMut(Progress),
    ) -> io::Result<()> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.uninstall_locked(options, on_progress)
    }

    /// Uninstall for the binary. Started from the install folder, the uninstaller copies itself into
    /// the temporary folder and starts the copy, which waits for this process to exit and then removes
    /// the whole install folder, this executable included.
    pub fn uninstall_running(
        &self,
        options: UninstallOptions,
        args: impl IntoIterator<Item = OsString>,
        wait_handle: Option<usize>,
    ) -> io::Result<()> {
        if self.prepare_uninstall(args, wait_handle)? {
            self.leave_install_dir();
            self.uninstall(options)?;
        }
        Ok(())
    }

    /// Returns false in the original process when the relocated copy will continue.
    pub(crate) fn prepare_uninstall(
        &self,
        args: impl IntoIterator<Item = OsString>,
        wait_handle: Option<usize>,
    ) -> io::Result<bool> {
        if let Some(handle) = wait_handle {
            self_delete::wait_for_exit(handle)?;
            // A running copy cannot delete itself, so each copy removes the old ones, also when the
            // user cancels and nothing else would clean up.
            if let Ok(exe) = std::env::current_exe() {
                self_delete::clean_stale(
                    &self.paths.temp_dir,
                    exe.parent().and_then(Path::file_name),
                );
            }
        } else {
            let current = std::env::current_exe()?.canonicalize()?;
            let installed = self.paths.install_dir.join(UNINSTALLER);
            if installed.canonicalize().is_ok_and(|path| path == current) {
                fs::create_dir_all(&self.paths.temp_dir)?;
                log::info!(
                    "Continuing from a copy in {}",
                    self.paths.temp_dir.display()
                );
                let args: Vec<OsString> = args.into_iter().collect();
                log::info!("Arguments for the copy: {args:?}");
                self_delete::relaunch(&current, &self.paths.temp_dir, args)?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn leave_install_dir(&self) {
        // A process whose current folder is the install folder would block its renaming.
        let _ = fs::create_dir_all(&self.paths.temp_dir);
        if let Err(error) = std::env::set_current_dir(&self.paths.temp_dir) {
            log::warn!("Could not leave the install folder: {error}");
        }
    }

    fn uninstall_locked(
        &self,
        options: UninstallOptions,
        on_progress: &mut dyn FnMut(Progress),
    ) -> io::Result<()> {
        self.cancel.begin();
        self.leave_install_dir();
        self.check_sandbox()?;
        let layout = self.inspect_install_dir(&[])?;
        self.check_cancelled()?;
        self.close_running_app(&layout, false, on_progress)?;
        let layout = self.inspect_install_dir(&[])?;
        self.commit()?;
        on_progress(Progress::Finishing);
        self.clean_stale_shortcut_stages();
        if let Ok(exe) = std::env::current_exe() {
            self_delete::clean_stale(&self.paths.temp_dir, exe.parent().and_then(Path::file_name));
        }
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        let removed = match layout {
            Layout::Absent => Removed::Nothing,
            Layout::Whole => {
                let removed = parent.join(format!("{name}.old-{}", random_id()?));
                fs_ops::retry_busy(|| fs::rename(dir, &removed))
                    .map_err(|error| swap_error(dir, error))?;
                Removed::Whole(removed)
            }
            Layout::Shared { known, .. } => {
                let backup = parent.join(format!("{name}.old-{}", random_id()?));
                fs::create_dir(&backup)?;
                let retired = ownership::retire(dir, &backup, &known)
                    .map_err(|error| swap_error(dir, error))?;
                Removed::Shared {
                    backup,
                    retired,
                    known,
                }
            }
        };
        let deregister = || -> io::Result<()> {
            for shortcut in [&self.paths.start_menu_dir, &self.paths.desktop_dir] {
                missing_ok(fs::remove_file(shortcut.join(LINK)))?;
            }
            for action in registry::uninstall_plan() {
                self.registry.remove(&action)?;
            }
            Ok(())
        };
        if let Err(error) = deregister() {
            match removed {
                Removed::Whole(old) => {
                    restore_old(dir, Some(&old));
                }
                Removed::Shared {
                    backup, retired, ..
                } => {
                    keep_or_remove(&retired, &backup);
                }
                Removed::Nothing => {}
            }
            return Err(error);
        }
        self.update_user_path(None, Some(dir));
        match removed {
            Removed::Whole(_) | Removed::Nothing => {}
            Removed::Shared { known, .. } => {
                ownership::prune_empty(dir, &known);
                // Fails, correctly, when other files remain.
                let _ = fs::remove_dir(dir);
            }
        }
        // The folders just retired and the leftovers of earlier runs go together, without ever
        // failing the uninstall.
        self.clean_old();
        // User data goes last: a failure above must never cost the user their settings.
        let mut data_error = None;
        if options.remove_user_data {
            for data in [&self.paths.roaming_data_dir, &self.paths.local_data_dir] {
                if let Err(error) = remove_dir(data) {
                    log::error!("Could not remove user data at {}: {error}", data.display());
                    data_error.get_or_insert(error);
                }
            }
        }
        if self.clean_firewall {
            crate::firewall::remove(self.firewall_prompt);
        }
        notify_associations(&self.registry);
        log::info!("Uninstalled Lanterna from {}", dir.display());
        data_error.map_or(Ok(()), Err)
    }

    pub(crate) fn inspect_install_dir(&self, payload: &[String]) -> io::Result<Layout> {
        let dir = &self.paths.install_dir;
        if !directory_exists(dir)? {
            return Ok(Layout::Absent);
        }
        if fs::read_dir(dir)?.next().is_none() {
            return Ok(Layout::Whole);
        }
        // Inno's file set applies only to a folder registered by Inno Setup for this very location.
        let owned = if let Some(uninstaller) = self.inno_uninstaller()? {
            Owned::Inno(uninstaller)
        } else if let Some(owned) = Owned::from_manifest(dir) {
            owned
        } else if dir.join(PLAYER).is_file() || self.registered_here(UNINSTALL_KEY)? {
            Owned::names(payload)
        } else {
            Owned::Nothing
        };
        let scan = ownership::scan(dir, &owned)?;
        Ok(if scan.foreign {
            Layout::Shared {
                known: scan.known,
                owned,
            }
        } else {
            Layout::Whole
        })
    }

    /// The uninstaller files of Lanterna's own Inno install in this folder: the key must be
    /// registered for this folder and its `UninstallString` must name an `unins###.exe` inside it.
    pub(crate) fn inno_uninstaller(
        &self,
    ) -> io::Result<Option<std::collections::BTreeSet<String>>> {
        if !self.registered_here(INNO_KEY)? {
            return Ok(None);
        }
        let Some(Value::String(command)) = self.registry.get(INNO_KEY, "UninstallString")? else {
            log::warn!(
                "The Inno Setup entry has no UninstallString: its uninstaller is left alone"
            );
            return Ok(None);
        };
        let found = ownership::inno_uninstaller(&command, &self.paths.install_dir);
        if found.is_none() {
            log::warn!(
                "The Inno Setup uninstaller {command} is not in the install folder: it is left alone"
            );
        }
        Ok(found)
    }

    pub(crate) fn registered_here(&self, key: &str) -> io::Result<bool> {
        match self.registry.get(key, "InstallLocation")? {
            Some(Value::String(location)) if Path::new(&location).is_absolute() => {
                Ok(path_key(Path::new(&location))? == path_key(&self.paths.install_dir)?)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn install_location(&self) -> (&Path, &str) {
        let dir = &self.paths.install_dir;
        (
            dir.parent().unwrap(),
            dir.file_name().unwrap().to_str().unwrap(),
        )
    }

    /// Removes shortcut staging folders that a killed setup left in the Start menu and on the Desktop.
    pub(crate) fn clean_stale_shortcut_stages(&self) {
        for dir in [&self.paths.start_menu_dir, &self.paths.desktop_dir] {
            crate::shortcut::clean_stale_stages(dir);
        }
    }

    /// Removes the `.old-` and `.failed-` leftovers of earlier operations. Best effort and never
    /// fatal: an antivirus scan, the search indexer or a process that is still exiting may hold a
    /// file for a moment, so each leftover is retried for a short while. What stays locked is
    /// logged and retried by the next setup or uninstall.
    pub(crate) fn clean_old(&self) {
        let (parent, name) = self.install_location();
        let mut pending = match leftovers(parent, name) {
            Ok(list) => list,
            Err(error) => {
                log::warn!(
                    "Could not look for old files in {}: {error}",
                    parent.display()
                );
                return;
            }
        };
        let deadline = Instant::now() + CLEAN_PATIENCE;
        let mut last_error = None;
        loop {
            pending.retain(|path| match remove_dir(path) {
                Ok(()) => false,
                Err(error) => {
                    last_error = Some(error);
                    true
                }
            });
            if pending.is_empty() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(CLEAN_RETRY);
        }
        if let Some(error) = last_error.filter(|_| !pending.is_empty()) {
            let left = pending
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            log::warn!("Old files will be retried on the next setup or uninstall: {left}: {error}");
        }
    }
}
