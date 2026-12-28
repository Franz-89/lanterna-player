//! The setup engine: paths, registry and cancellation, with install and uninstall in the engine folder.

mod install;
mod uninstall;

use super::cancel::CLOSE_TIMEOUT;
use super::cancel::CancelHandle;
use super::options::DowngradeRefused;
use super::options::PreviousChoices;
use super::options::SilentOptions;
use super::options::choose_silent;
use super::options::is_downgrade;
use super::paths::COMMAND_DIR;
use super::paths::Environment;
use super::paths::LINK;
use super::paths::PLAYER;
use super::paths::Paths;
use super::pathutil::is_inside;
use super::pathutil::normalize;
use super::pathutil::path_key;
use crate::fs_ops;
use crate::fs_ops::Scratch;
use crate::ownership;
use crate::registry;
use crate::registry::Registry;
use crate::registry::{INNO_KEY, PRODUCT_KEY, UNINSTALL_KEY, Value};
use crate::win::notify_environment;
use lanterna_core::Settings;
use lanterna_core::settings::SETTINGS_FILE;
use lanterna_kit::util::os_languages;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

pub struct Engine {
    pub(crate) paths: Paths,
    pub(crate) registry: Registry,
    cancel: CancelHandle,
    close_timeout: Duration,
    /// Set in test mode: every folder the engine touches must really lie below it.
    test_root: Option<PathBuf>,
    /// Silent installs may replace a newer version (`/ALLOW-DOWNGRADE`).
    allow_downgrade: bool,
    /// Uninstall removes the cast firewall rule (real environment only, never in a sandbox).
    clean_firewall: bool,
    /// The firewall cleanup may show a UAC prompt (not in a silent uninstall).
    firewall_prompt: bool,
}

impl Engine {
    pub fn new(mut paths: Paths, registry: Registry) -> io::Result<Self> {
        paths.install_dir = normalize(&paths.install_dir)?;
        let dir = &paths.install_dir;
        if dir.file_name().and_then(OsStr::to_str).is_none() {
            return Err(io::Error::other(
                "The install directory needs a Unicode name and a parent",
            ));
        }
        let target = path_key(dir)?;
        for protected in [
            &paths.temp_dir,
            &paths.start_menu_dir,
            &paths.desktop_dir,
            &paths.settings_dir,
            &paths.roaming_data_dir,
            &paths.local_data_dir,
        ] {
            if path_key(protected)?.starts_with(&target) {
                return Err(io::Error::other(format!(
                    "{} contains a protected directory",
                    dir.display()
                )));
            }
        }
        for data in [
            &paths.roaming_data_dir,
            &paths.local_data_dir,
            &paths.settings_dir,
        ] {
            if target.starts_with(path_key(data)?) {
                return Err(io::Error::other(format!(
                    "{} overlaps Lanterna user data",
                    dir.display()
                )));
            }
        }
        Ok(Self {
            paths,
            registry,
            cancel: CancelHandle::default(),
            close_timeout: CLOSE_TIMEOUT,
            test_root: None,
            allow_downgrade: false,
            clean_firewall: false,
            firewall_prompt: true,
        })
    }

    /// A handle that cancels the running install or uninstall while it extracts or closes the app.
    /// Once the operation has committed to replacing the files, cancelling is refused.
    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }

    /// Changes how long a running Lanterna gets to close.
    #[must_use]
    pub fn with_close_timeout(mut self, timeout: Duration) -> Self {
        self.close_timeout = timeout;
        self
    }

    /// Builds the engine for the real user, or for a sandbox when `test_root` is set.
    pub fn for_environment(
        test_root: Option<&Path>,
        override_dir: Option<PathBuf>,
    ) -> io::Result<Self> {
        let environment = Environment::select(test_root)?;
        let has_override = override_dir.is_some();
        let Environment {
            mut paths,
            registry,
            test_root,
        } = environment.with_install_dir(override_dir)?;
        if !has_override {
            for key in [UNINSTALL_KEY, INNO_KEY] {
                if let Some(Value::String(dir)) = registry.get(key, "InstallLocation")?
                    && Path::new(&dir).is_absolute()
                {
                    // A sandbox never follows the registry to a folder outside its root.
                    if let Some(root) = &test_root
                        && !is_inside(Path::new(&dir), root)?
                    {
                        return Err(io::Error::other(format!(
                            "In test mode the registered install folder {dir} must be inside the test root"
                        )));
                    }
                    paths.install_dir = dir.into();
                    break;
                }
            }
        }
        let mut engine = Self::new(paths, registry)?;
        engine.clean_firewall = test_root.is_none();
        engine.test_root = test_root;
        Ok(engine)
    }

    /// A silent uninstall never shows the UAC prompt for the firewall rule.
    #[must_use]
    pub fn without_firewall_prompt(mut self) -> Self {
        self.firewall_prompt = false;
        self
    }

    /// Lets a silent install replace a newer version with an older one.
    #[must_use]
    pub fn with_allow_downgrade(mut self, allow: bool) -> Self {
        self.allow_downgrade = allow;
        self
    }

    /// The version already installed: `None` when nothing is installed, `Some(None)` when the
    /// install is there but its version is unknown.
    pub(crate) fn installed_version(&self) -> io::Result<Option<Option<String>>> {
        for key in [UNINSTALL_KEY, INNO_KEY] {
            if self.registered_here(key)? {
                if let Some(Value::String(version)) = self.registry.get(key, "DisplayVersion")?
                    && !version.trim().is_empty()
                {
                    return Ok(Some(Some(version)));
                }
                return Ok(Some(ownership::installed_version(&self.paths.install_dir)));
            }
        }
        let dir = &self.paths.install_dir;
        Ok(dir
            .join(PLAYER)
            .is_file()
            .then(|| ownership::installed_version(dir)))
    }

    /// Refuses, before anything is changed, to put an older version over a newer one.
    fn check_downgrade(&self, offered: &str, allowed: bool) -> io::Result<()> {
        if allowed {
            return Ok(());
        }
        if let Some(Some(installed)) = self.installed_version()?
            && is_downgrade(offered, &installed)
        {
            return Err(io::Error::other(DowngradeRefused {
                installed,
                offered: offered.to_owned(),
            }));
        }
        Ok(())
    }

    /// Makes the engine treat `root` as a test root (see `for_environment`).
    #[must_use]
    pub fn with_test_root(mut self, root: PathBuf) -> Self {
        self.test_root = Some(root);
        self
    }

    /// In test mode, refuses folders that reach outside the test root through a junction or
    /// symbolic link: the check is on the real, resolved location, not on the spelling of the path.
    fn check_sandbox(&self) -> io::Result<()> {
        let Some(root) = &self.test_root else {
            return Ok(());
        };
        let real_root = fs::canonicalize(root)?;
        let paths = &self.paths;
        for path in [
            &paths.install_dir,
            &paths.start_menu_dir,
            &paths.desktop_dir,
            &paths.roaming_data_dir,
            &paths.local_data_dir,
            &paths.settings_dir,
            &paths.temp_dir,
        ] {
            // Every existing folder between the root and the path must be a plain one.
            let mut ancestors: Vec<&Path> = path
                .ancestors()
                .take_while(|ancestor| {
                    is_inside(ancestor, root).unwrap_or(false)
                        && path_key(ancestor).ok() != path_key(root).ok()
                })
                .collect();
            ancestors.reverse();
            for ancestor in &ancestors {
                match fs::symlink_metadata(ancestor) {
                    Ok(meta) if fs_ops::is_reparse_point(&meta) => {
                        return Err(io::Error::other(format!(
                            "In test mode {} must not be a junction or link",
                            ancestor.display()
                        )));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                    Err(error) => return Err(error),
                }
            }
            let existing = path
                .ancestors()
                .find(|ancestor| ancestor.exists())
                .unwrap_or(path);
            if !fs::canonicalize(existing)?.starts_with(&real_root) {
                return Err(io::Error::other(format!(
                    "In test mode {} resolves outside the test root",
                    path.display()
                )));
            }
        }
        Ok(())
    }

    /// The folder of another install that the registry still names, if any.
    pub(crate) fn previous_install_dir(&self) -> Option<PathBuf> {
        let Ok(Some(Value::String(dir))) = self.registry.get(UNINSTALL_KEY, "InstallLocation")
        else {
            return None;
        };
        let other = Path::new(&dir).is_absolute()
            && !matches!(self.registered_here(UNINSTALL_KEY), Ok(true));
        other.then(|| dir.into())
    }

    /// Puts the command folder of `add` on the user's `PATH` and takes that of `remove` off it,
    /// then tells the open programs. It never fails a setup: what cannot be changed is logged
    /// and left as it is.
    pub(crate) fn update_user_path(&self, add: Option<&Path>, remove: Option<&Path>) {
        let changed = self.registry.edit_user_path(|current| {
            let without =
                remove.and_then(|dir| registry::path_without(current, &dir.join(COMMAND_DIR)));
            let base = without.as_deref().unwrap_or(current);
            add.and_then(|dir| registry::path_with(base, &dir.join(COMMAND_DIR)))
                .or(without)
        });
        match changed {
            Ok(true) => notify_environment(&self.registry),
            Ok(false) => {}
            Err(error) => log::warn!("The PATH of the user is left as it is: {error}"),
        }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn silent_options(&self, requested_language: Option<&str>) -> io::Result<SilentOptions> {
        let dir = &self.paths.install_dir;
        let mut previous = PreviousChoices::default();
        if dir.join(PLAYER).is_file()
            || self.registered_here(UNINSTALL_KEY)?
            || self.registered_here(INNO_KEY)?
        {
            previous.desktop = self.paths.desktop_dir.join(LINK).try_exists()?;
            if let Some(Value::Dword(value)) = self.registry.get(PRODUCT_KEY, "AutoUpdate")? {
                previous.auto_update = Some(value != 0);
            }
            if let Some(Value::String(language)) = self.registry.get(PRODUCT_KEY, "Language")? {
                previous.registry_language = Some(language);
            }
            previous.app_language = self.app_language().unwrap_or_else(|error| {
                log::warn!("Could not read the app language: {error}");
                None
            });
        }
        Ok(choose_silent(previous, requested_language, &os_languages()))
    }

    pub(crate) fn app_language(&self) -> io::Result<Option<String>> {
        Ok(self
            .app_settings()?
            .and_then(|settings| settings.ui_language))
    }

    pub(crate) fn app_settings(&self) -> io::Result<Option<Settings>> {
        let settings = self.paths.settings_dir.join(SETTINGS_FILE);
        let bytes = match fs::read(&settings) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // Settings::load repairs invalid files. Let it do that to a private copy.
        let scratch = Scratch::new(&self.paths.temp_dir, "Lanterna.settings-")?;
        fs::write(scratch.path().join(SETTINGS_FILE), bytes)?;
        Settings::load(scratch.path())
            .map(Some)
            .map_err(io::Error::other)
    }
}
