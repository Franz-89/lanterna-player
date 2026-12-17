//! Per-user Lanterna setup engine for Windows.
pub mod cli;
pub mod payload;
pub mod registry;

mod fs_ops;
mod self_delete;
mod win;

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lanterna_core::Settings;
use lanterna_core::settings::SETTINGS_FILE;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs,
    FOLDERID_RoamingAppData};

use fs_ops::{Scratch, directory_exists, missing_ok, operation_lock, remove_dir};
use payload::Manifest;
pub use registry::Registry;
use registry::{INNO_KEY, PRODUCT_KEY, Removal, UNINSTALL_KEY, Value};
use win::{known_folder, notify_associations, save_shortcut, windows_languages};
pub use win::random_id;

const LINK: &str = "Lanterna.lnk";
const PLAYER: &str = "lanterna.exe";
const UNINSTALLER: &str = "lanterna-uninstall.exe";

#[derive(Clone, Debug)]
pub struct Paths {
    pub install_dir: PathBuf,
    pub start_menu_dir: PathBuf,
    pub desktop_dir: PathBuf,
    pub roaming_data_dir: PathBuf,
    pub local_data_dir: PathBuf,
    pub settings_dir: PathBuf,
    pub temp_dir: PathBuf,
}

impl Paths {
    pub fn for_current_user() -> io::Result<Self> {
        let local = known_folder(&FOLDERID_LocalAppData)?;
        let roaming = known_folder(&FOLDERID_RoamingAppData)?;
        Ok(Self {
            install_dir: local.join(r"Programs\Lanterna"),
            start_menu_dir: known_folder(&FOLDERID_Programs)?,
            desktop_dir: known_folder(&FOLDERID_Desktop)?,
            roaming_data_dir: roaming.join("Lanterna"),
            local_data_dir: local.join("Lanterna"),
            settings_dir: lanterna_core::default_dirs().config_dir,
            temp_dir: std::env::temp_dir(),
        })
    }
}

/// File inside a test root that remembers its private registry sandbox ID between runs.
pub const TEST_REGISTRY_ID_FILE: &str = "registry-id.txt";

impl Paths {
    /// Every directory below one test root, so nothing of the real user profile is touched.
    pub fn sandbox(root: &Path) -> Self {
        let roaming = root.join("AppData").join("Lanterna");
        Self {
            install_dir: root.join("Programs").join("Lanterna"),
            start_menu_dir: root.join("StartMenu"),
            desktop_dir: root.join("Desktop"),
            settings_dir: roaming.clone(),
            roaming_data_dir: roaming,
            local_data_dir: root.join("LocalAppData").join("Lanterna"),
            temp_dir: root.join("Temp"),
        }
    }
}

/// The only place that chooses between production and test locations.
///
/// Production values are used only when no test root was requested. A test root switches the
/// install directory, Start menu, desktop, data directories, temporary files and the registry
/// (to `HKCU\Software\LanternaSetupTest\<id>`) at once.
pub struct Environment {
    pub paths: Paths,
    pub registry: Registry,
    pub test_root: Option<PathBuf>,
}

impl Environment {
    pub fn production() -> io::Result<Self> {
        Ok(Self { paths: Paths::for_current_user()?, registry: Registry::current_user(), test_root: None })
    }

    pub fn test(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        // Not canonicalize: the shell link API rejects \\?\ paths.
        let root = std::path::absolute(root)?;
        let file = root.join(TEST_REGISTRY_ID_FILE);
        let id = match fs::read_to_string(&file) {
            Ok(id) => id.trim().to_owned(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let id = random_id()?;
                fs::write(&file, &id)?;
                id
            }
            Err(error) => return Err(error),
        };
        Ok(Self { paths: Paths::sandbox(&root), registry: Registry::sandbox(&id)?, test_root: Some(root) })
    }

    pub fn select(test_root: Option<&Path>) -> io::Result<Self> {
        test_root.map_or_else(Self::production, Self::test)
    }

    /// Applies a `/DIR` override. In a test root it must stay inside that root.
    pub fn with_install_dir(mut self, dir: Option<PathBuf>) -> io::Result<Self> {
        if let Some(dir) = dir {
            let dir = std::path::absolute(dir)?;
            if let Some(root) = &self.test_root
                && !path_key(&dir)?.starts_with(path_key(root)?)
            {
                return Err(io::Error::other("In test mode /DIR must be inside the test root"));
            }
            self.paths.install_dir = dir;
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallOptions {
    pub desktop_shortcut: bool,
    pub auto_update: bool,
    pub language: String,
    pub file_type_video: String,
    pub file_type_audio: String,
    pub app_description: String,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            desktop_shortcut: false,
            auto_update: true,
            language: "en".into(),
            file_type_video: "File video Lanterna".into(),
            file_type_audio: "File audio Lanterna".into(),
            app_description: "Lettore video e musicale veloce e leggero.".into(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SilentOptions {
    pub install: InstallOptions,
    /// Language for the eventual localized association text. Keep the saved installer choice separately.
    pub association_language: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UninstallOptions {
    pub remove_user_data: bool,
}

#[derive(Default)]
struct PreviousChoices {
    desktop: bool,
    auto_update: Option<bool>,
    registry_language: Option<String>,
    app_language: Option<String>,
}

fn match_language(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    let mut parts = tag.split('-');
    match parts.next().unwrap_or_default() {
        "it" | "italian" => Some("it"),
        "en" | "english" => Some("en"),
        "es" => Some("es"),
        "fr" => Some("fr"),
        "de" => Some("de"),
        "pt" => Some("pt-BR"),
        "ru" => Some("ru"),
        "zh" if !parts.any(|part| matches!(part, "tw" | "hk" | "mo" | "hant")) => Some("zh-Hans"),
        "ja" => Some("ja"),
        "ko" => Some("ko"),
        _ => None,
    }
}

fn choose_silent(previous: PreviousChoices, requested: Option<&str>, windows: &[String]) -> SilentOptions {
    let system = || windows.iter().find_map(|tag| match_language(tag)).unwrap_or("en");
    let requested = requested.and_then(match_language);
    let installer = previous.registry_language.filter(|tag| !tag.trim().is_empty());
    let language = installer.clone().unwrap_or_else(|| requested.unwrap_or_else(system).into());
    let association_language = previous.app_language.as_deref().and_then(match_language)
        .or_else(|| installer.as_deref().and_then(match_language))
        .or(requested)
        .unwrap_or_else(system)
        .into();
    SilentOptions {
        install: InstallOptions {
            desktop_shortcut: previous.desktop,
            auto_update: previous.auto_update.unwrap_or(true),
            language,
            ..InstallOptions::default()
        },
        association_language,
    }
}

pub struct Engine {
    paths: Paths,
    registry: Registry,
}

impl Engine {
    pub fn new(mut paths: Paths, registry: Registry) -> io::Result<Self> {
        paths.install_dir = std::path::absolute(&paths.install_dir)?;
        let dir = &paths.install_dir;
        if dir.file_name().and_then(OsStr::to_str).is_none() {
            return Err(io::Error::other("The install directory needs a Unicode name and a parent"));
        }
        let target = path_key(dir)?;
        for protected in [&paths.temp_dir, &paths.start_menu_dir, &paths.desktop_dir,
            &paths.settings_dir, &paths.roaming_data_dir, &paths.local_data_dir]
        {
            if path_key(protected)?.starts_with(&target) {
                return Err(io::Error::other(format!("{} contains a protected directory", dir.display())));
            }
        }
        for data in [&paths.roaming_data_dir, &paths.local_data_dir, &paths.settings_dir] {
            if target.starts_with(path_key(data)?) {
                return Err(io::Error::other(format!("{} overlaps Lanterna user data", dir.display())));
            }
        }
        Ok(Self { paths, registry })
    }

    /// Builds the engine for the real user, or for a sandbox when `test_root` is set.
    pub fn for_environment(test_root: Option<&Path>, override_dir: Option<PathBuf>) -> io::Result<Self> {
        let environment = Environment::select(test_root)?;
        let has_override = override_dir.is_some();
        let Environment { mut paths, registry, .. } = environment.with_install_dir(override_dir)?;
        if !has_override {
            for key in [UNINSTALL_KEY, INNO_KEY] {
                if let Some(Value::String(dir)) = registry.get(key, "InstallLocation")?
                    && Path::new(&dir).is_absolute()
                {
                    paths.install_dir = dir.into();
                    break;
                }
            }
        }
        Self::new(paths, registry)
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn silent_options(&self, requested_language: Option<&str>) -> io::Result<SilentOptions> {
        let dir = &self.paths.install_dir;
        let mut previous = PreviousChoices::default();
        if dir.join(PLAYER).is_file() || self.registered_here(UNINSTALL_KEY)?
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
        Ok(choose_silent(previous, requested_language, &windows_languages()))
    }

    fn app_language(&self) -> io::Result<Option<String>> {
        let settings = self.paths.settings_dir.join(SETTINGS_FILE);
        let bytes = match fs::read(&settings) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // Settings::load repairs invalid files. Let it do that to a private copy.
        let scratch = Scratch::new(&self.paths.temp_dir, "Lanterna.settings-")?;
        fs::write(scratch.path().join(SETTINGS_FILE), bytes)?;
        Settings::load(scratch.path()).map(|settings| settings.ui_language).map_err(io::Error::other)
    }

    pub fn install_silent(&self, data: &[u8], language: Option<&str>) -> io::Result<Manifest> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        let options = self.silent_options(language)?;
        log::info!("Installer language: {}. Association language: {}.",
            options.install.language, options.association_language);
        self.install_locked(data, &options.install)
    }

    pub fn install(&self, data: &[u8], options: &InstallOptions) -> io::Result<Manifest> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.install_locked(data, options)
    }

    fn install_locked(&self, data: &[u8], options: &InstallOptions) -> io::Result<Manifest> {
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        let installed = self.checked_install_directory()?;
        let retire_inno = self.registered_here(INNO_KEY)?;
        let stage = Scratch::new(parent, &format!("{name}.new-"))?;
        log::info!("Extracting to {}", stage.path().display());
        let manifest = payload::extract(data, stage.path())?;
        let start = Shortcut::prepare(self.paths.start_menu_dir.join(LINK), dir, true)?;
        let desktop = Shortcut::prepare(self.paths.desktop_dir.join(LINK), dir, options.desktop_shortcut)?;

        let old = if installed {
            let from = parent.join(format!("{name}.old-{}", random_id()?));
            fs::rename(dir, &from).map_err(|error| swap_error(dir, error))?;
            Some(from)
        } else {
            None
        };
        if let Err(error) = fs::rename(stage.path(), dir) {
            restore_old(dir, old.as_deref());
            return Err(swap_error(dir, error));
        }
        // The staging guard now points to a name that no longer exists.
        drop(stage);

        let entries = registry::install_plan(dir, options, &manifest.version, manifest.size_kib());
        if let Err(error) = self.publish(&entries, [&start, &desktop]) {
            if let Err(rollback) = remove_dir(dir) {
                log::error!("Could not remove the failed installation at {}: {rollback}", dir.display());
            }
            restore_old(dir, old.as_deref());
            return Err(error);
        }

        if retire_inno
            && let Err(error) = self.registry.remove(&Removal::Tree(INNO_KEY.into()))
        {
            log::warn!("Could not remove the previous Inno Setup uninstall entry: {error}");
        }

        if let Err(error) = self.clean_old() {
            log::warn!("Old files will be retried on the next setup or uninstall: {error}");
        }
        notify_associations(&self.registry);
        log::info!("Installed Lanterna {} at {}", manifest.version, dir.display());
        Ok(manifest)
    }

    fn publish(&self, entries: &[registry::Entry], shortcuts: [&Shortcut; 2]) -> io::Result<()> {
        for (index, shortcut) in shortcuts.iter().enumerate() {
            if let Err(error) = shortcut.apply() {
                for applied in shortcuts[..index].iter().rev() {
                    applied.restore();
                }
                return Err(error);
            }
        }
        if let Err(error) = self.registry.register(entries) {
            for shortcut in shortcuts.into_iter().rev() {
                shortcut.restore();
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn uninstall(&self, options: UninstallOptions) -> io::Result<()> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.uninstall_locked(options)
    }

    pub fn uninstall_running(&self, options: UninstallOptions) -> io::Result<()> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        let current = std::env::current_exe()?.canonicalize()?;
        let installed = self.paths.install_dir.join(UNINSTALLER);
        if installed.canonicalize().is_ok_and(|path| path == current) {
            let (parent, name) = self.install_location();
            return self_delete::while_parked(&installed, parent, &format!("{name}.self-"),
                || self.uninstall_locked(options));
        }
        self.uninstall_locked(options)
    }

    fn uninstall_locked(&self, options: UninstallOptions) -> io::Result<()> {
        self.checked_install_directory()?;
        self.clean_old()?;
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        let removed = if directory_exists(dir)? {
            let removed = parent.join(format!("{name}.old-{}", random_id()?));
            fs::rename(dir, &removed).map_err(|error| swap_error(dir, error))?;
            Some(removed)
        } else {
            None
        };
        let deregister = || -> io::Result<()> {
            if options.remove_user_data {
                remove_dir(&self.paths.roaming_data_dir)?;
                remove_dir(&self.paths.local_data_dir)?;
            }
            for shortcut in [&self.paths.start_menu_dir, &self.paths.desktop_dir] {
                missing_ok(fs::remove_file(shortcut.join(LINK)))?;
            }
            for action in registry::uninstall_plan() {
                self.registry.remove(&action)?;
            }
            Ok(())
        };
        if let Err(error) = deregister() {
            restore_old(dir, removed.as_deref());
            return Err(error);
        }
        if let Some(removed) = removed
            && let Err(error) = remove_dir(&removed)
        {
            log::warn!("Old files will be retried on the next setup or uninstall: {error}");
        }
        notify_associations(&self.registry);
        log::info!("Uninstalled Lanterna from {}", dir.display());
        Ok(())
    }

    fn checked_install_directory(&self) -> io::Result<bool> {
        let dir = &self.paths.install_dir;
        let exists = directory_exists(dir)?;
        if exists && fs::read_dir(dir)?.next().is_some()
            && !dir.join(PLAYER).is_file()
            && !self.registered_here(UNINSTALL_KEY)?
        {
            return Err(io::Error::other(format!("{} is occupied by files outside a Lanterna installation", dir.display())));
        }
        Ok(exists)
    }

    fn registered_here(&self, key: &str) -> io::Result<bool> {
        match self.registry.get(key, "InstallLocation")? {
            Some(Value::String(location)) if Path::new(&location).is_absolute() =>
                Ok(path_key(Path::new(&location))? == path_key(&self.paths.install_dir)?),
            _ => Ok(false),
        }
    }

    fn install_location(&self) -> (&Path, &str) {
        let dir = &self.paths.install_dir;
        (dir.parent().unwrap(), dir.file_name().unwrap().to_str().unwrap())
    }

    fn clean_old(&self) -> io::Result<()> {
        let (parent, name) = self.install_location();
        if !parent.try_exists()? {
            return Ok(());
        }
        let prefix = format!("{name}.old-");
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            if let Some(id) = entry.file_name().to_str().and_then(|name| name.strip_prefix(&prefix))
                && id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
                && directory_exists(&entry.path())?
            {
                remove_dir(&entry.path())?;
            }
        }
        Ok(())
    }
}

fn path_key(path: &Path) -> io::Result<PathBuf> {
    Ok(PathBuf::from(std::path::absolute(path)?.to_string_lossy().to_uppercase()))
}

fn swap_error(dir: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("Could not swap {}. Close Lanterna and retry: {error}", dir.display()))
}

fn restore_old(dir: &Path, old: Option<&Path>) {
    if let Some(old) = old
        && let Err(error) = fs::rename(old, dir)
    {
        log::error!("Could not restore {} from {}: {error}", dir.display(), old.display());
    }
}

struct Shortcut {
    path: PathBuf,
    stage: Option<Scratch>,
    previous: Option<Vec<u8>>,
    create: bool,
}

impl Shortcut {
    fn prepare(path: PathBuf, install_dir: &Path, create: bool) -> io::Result<Self> {
        let previous = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let stage = if create || previous.is_some() {
            let stage = Scratch::new(path.parent().unwrap(), ".Lanterna.link-")?;
            if create {
                save_shortcut(&stage.path().join(LINK), install_dir)?;
            }
            if let Some(previous) = &previous {
                fs::write(stage.path().join("previous.lnk"), previous)?;
            }
            Some(stage)
        } else {
            None
        };
        Ok(Self { path, stage, previous, create })
    }

    fn apply(&self) -> io::Result<()> {
        if self.create {
            fs::rename(self.stage.as_ref().unwrap().path().join(LINK), &self.path)
        } else if self.previous.is_some() {
            missing_ok(fs::remove_file(&self.path))
        } else {
            Ok(())
        }
    }

    fn restore(&self) {
        let result = if self.previous.is_some() {
            fs::rename(self.stage.as_ref().unwrap().path().join("previous.lnk"), &self.path)
        } else if self.create {
            missing_ok(fs::remove_file(&self.path))
        } else {
            Ok(())
        };
        if let Err(error) = result {
            log::error!("Could not restore {}: {error}", self.path.display());
        }
    }
}
