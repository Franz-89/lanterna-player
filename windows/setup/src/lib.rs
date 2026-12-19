//! Per-user Lanterna setup engine for Windows.
pub mod cli;
pub mod payload;
pub mod registry;
pub mod ui;

mod fs_ops;
mod ownership;
mod restart;
mod self_delete;
mod win;

#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::Settings;
use lanterna_kit::strings::{Key, Lang, text_in};
use lanterna_core::settings::SETTINGS_FILE;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs,
    FOLDERID_RoamingAppData};

use fs_ops::{Scratch, directory_exists, missing_ok, operation_lock, remove_dir};
use ownership::{Owned, Placed, Retired};
use payload::Manifest;
pub use registry::Registry;
use registry::{INNO_KEY, PRODUCT_KEY, Removal, UNINSTALL_KEY, Value};
use win::{known_folder, notify_associations, save_shortcut, windows_languages};
pub use win::random_id;

const LINK: &str = "Lanterna.lnk";
const PLAYER: &str = "lanterna.exe";
/// How long a locked leftover is retried, and how often.
const CLEAN_PATIENCE: Duration = Duration::from_secs(2);
const CLEAN_RETRY: Duration = Duration::from_millis(100);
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
            let dir = normalize(&dir)?;
            if let Some(root) = &self.test_root
                && !is_inside(&dir, root)?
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

impl InstallOptions {
    /// Options whose registry texts are written in `texts`, the association language.
    pub fn localized(language: &str, texts: Lang) -> Self {
        Self {
            desktop_shortcut: false,
            auto_update: true,
            language: language.into(),
            file_type_video: text_in(texts, Key::FileTypeVideo).into(),
            file_type_audio: text_in(texts, Key::FileTypeAudio).into(),
            app_description: text_in(texts, Key::AppDescription).into(),
        }
    }
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self::localized("en", Lang::En)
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

#[derive(Debug)]
struct RolledBack(io::Error);

impl std::fmt::Display for RolledBack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for RolledBack {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn with_rollback(error: io::Error, restored: bool) -> io::Error {
    if restored {
        io::Error::new(error.kind(), RolledBack(error))
    } else {
        error
    }
}

fn rolled_back(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<RolledBack>())
}

/// The kit's matching, plus the language names Inno Setup accepts for `/LANG`.
fn match_language(tag: &str) -> Option<Lang> {
    let named = match tag.trim().to_ascii_lowercase().as_str() {
        "italian" => Some("it"),
        "english" => Some("en"),
        _ => None,
    };
    lanterna_kit::strings::match_language(named.unwrap_or(tag))
}

fn choose_silent(previous: PreviousChoices, requested: Option<&str>, windows: &[String]) -> SilentOptions {
    let system = || windows.iter().find_map(|tag| match_language(tag)).unwrap_or(Lang::En);
    let requested = requested.and_then(match_language);
    let installer = previous.registry_language.filter(|tag| !tag.trim().is_empty());
    let language = installer.clone().unwrap_or_else(|| requested.unwrap_or_else(system).code().into());
    let association = previous.app_language.as_deref().and_then(match_language)
        .or_else(|| installer.as_deref().and_then(match_language))
        .or(requested)
        .unwrap_or_else(system);
    SilentOptions {
        install: InstallOptions {
            desktop_shortcut: previous.desktop,
            auto_update: previous.auto_update.unwrap_or(true),
            ..InstallOptions::localized(&language, association)
        },
        association_language: association.code().into(),
    }
}

const IDLE: u8 = 0;
const CANCEL_REQUESTED: u8 = 1;
const COMMITTED: u8 = 2;

/// Lets another thread cancel an install or uninstall. One atomic state decides whether the
/// cancellation or the commit to the file swap came first, so they can never both succeed.
#[derive(Clone, Debug, Default)]
pub struct CancelHandle(Arc<AtomicU8>);

impl CancelHandle {
    /// Asks the operation to stop. False when it has already committed to the file swap.
    pub fn request(&self) -> bool {
        match self.0.compare_exchange(IDLE, CANCEL_REQUESTED, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) | Err(CANCEL_REQUESTED) => true,
            Err(_) => false,
        }
    }

    /// Whether the operation went past the point where it can still be cancelled.
    pub fn is_committed(&self) -> bool {
        self.0.load(Ordering::SeqCst) == COMMITTED
    }

    /// Makes an engine that already went through a swap cancellable again.
    fn begin(&self) {
        let _ = self.0.compare_exchange(COMMITTED, IDLE, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// The error for an accepted cancellation, which is used up so that the engine can run again.
    fn consume(&self) -> io::Error {
        self.0.store(IDLE, Ordering::SeqCst);
        cancelled()
    }

    fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) == CANCEL_REQUESTED
    }

    fn commit(&self) -> bool {
        matches!(self.0.compare_exchange(IDLE, COMMITTED, Ordering::SeqCst, Ordering::SeqCst), Ok(_) | Err(COMMITTED))
    }
}

/// The error of an operation that stopped because it was cancelled.
#[derive(Debug)]
struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The setup operation was cancelled")
    }
}

impl std::error::Error for Cancelled {}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, Cancelled)
}

/// Whether `error` says the operation was cancelled by the user.
pub fn is_cancelled(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Cancelled>())
}

/// What an install or uninstall is doing, for a progress display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Bytes of file contents written so far, out of all of them.
    Extract { done: u64, total: u64 },
    /// A running Lanterna is being asked to close.
    ClosingApp,
    /// The file swap and publication are about to start.
    Finishing,
}

/// How long a running Lanterna gets to close before the update gives up.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);
/// Extract progress is reported at most this often (about 60 times a second).
const PROGRESS_INTERVAL: Duration = Duration::from_millis(16);

/// The silent install exactly as the setup program runs it: the engine for the requested
/// environment, with the user's previous choices kept.
pub fn run_silent_install(args: &cli::Args, payload: &[u8]) -> io::Result<Manifest> {
    Engine::for_environment(args.test_root.as_deref(), args.dir.clone())?
        .install_silent(payload, args.language.as_deref())
}

pub struct Engine {
    paths: Paths,
    registry: Registry,
    cancel: CancelHandle,
    close_timeout: Duration,
    /// Set in test mode: every folder the engine touches must really lie below it.
    test_root: Option<PathBuf>,
}

impl Engine {
    pub fn new(mut paths: Paths, registry: Registry) -> io::Result<Self> {
        paths.install_dir = normalize(&paths.install_dir)?;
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
        Ok(Self { paths, registry, cancel: CancelHandle::default(), close_timeout: CLOSE_TIMEOUT, test_root: None })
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
    pub fn for_environment(test_root: Option<&Path>, override_dir: Option<PathBuf>) -> io::Result<Self> {
        let environment = Environment::select(test_root)?;
        let has_override = override_dir.is_some();
        let Environment { mut paths, registry, test_root } = environment.with_install_dir(override_dir)?;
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
                            "In test mode the registered install folder {dir} must be inside the test root")));
                    }
                    paths.install_dir = dir.into();
                    break;
                }
            }
        }
        let mut engine = Self::new(paths, registry)?;
        engine.test_root = test_root;
        Ok(engine)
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
        let Some(root) = &self.test_root else { return Ok(()) };
        let real_root = fs::canonicalize(root)?;
        let paths = &self.paths;
        for path in [&paths.install_dir, &paths.start_menu_dir, &paths.desktop_dir, &paths.roaming_data_dir,
            &paths.local_data_dir, &paths.settings_dir, &paths.temp_dir]
        {
            // Every existing folder between the root and the path must be a plain one.
            let mut ancestors: Vec<&Path> = path.ancestors().take_while(|ancestor| is_inside(ancestor, root).unwrap_or(false)
                && path_key(ancestor).ok() != path_key(root).ok()).collect();
            ancestors.reverse();
            for ancestor in &ancestors {
                match fs::symlink_metadata(ancestor) {
                    Ok(meta) if fs_ops::is_reparse_point(&meta) => return Err(io::Error::other(format!(
                        "In test mode {} must not be a junction or link", ancestor.display()))),
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                    Err(error) => return Err(error),
                }
            }
            let existing = path.ancestors().find(|ancestor| ancestor.exists()).unwrap_or(path);
            if !fs::canonicalize(existing)?.starts_with(&real_root) {
                return Err(io::Error::other(format!(
                    "In test mode {} resolves outside the test root", path.display())));
            }
        }
        Ok(())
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
        Ok(self.app_settings()?.and_then(|settings| settings.ui_language))
    }

    fn app_settings(&self) -> io::Result<Option<Settings>> {
        let settings = self.paths.settings_dir.join(SETTINGS_FILE);
        let bytes = match fs::read(&settings) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // Settings::load repairs invalid files. Let it do that to a private copy.
        let scratch = Scratch::new(&self.paths.temp_dir, "Lanterna.settings-")?;
        fs::write(scratch.path().join(SETTINGS_FILE), bytes)?;
        Settings::load(scratch.path()).map(Some).map_err(io::Error::other)
    }

    pub fn install_silent(&self, data: &[u8], language: Option<&str>) -> io::Result<Manifest> {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        let options = self.silent_options(language)?;
        log::info!("Installer language: {}. Association language: {}.",
            options.install.language, options.association_language);
        self.install_locked(data, &options.install, false, &mut |_| {})
    }

    pub fn install(&self, data: &[u8], options: &InstallOptions) -> io::Result<Manifest> {
        self.install_with_progress(data, options, &mut |_| {})
    }

    pub fn install_with_progress(&self, data: &[u8], options: &InstallOptions,
        on_progress: &mut dyn FnMut(Progress)) -> io::Result<Manifest>
    {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.install_locked(data, options, false, on_progress)
    }

    fn install_interactive(&self, data: &[u8], options: &InstallOptions, on_progress: &mut dyn FnMut(Progress))
        -> io::Result<Manifest>
    {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.install_locked(data, options, true, on_progress)
    }

    // An explicit player preference takes precedence over the installer's registry default.
    fn apply_auto_update_preference(&self, enabled: bool) -> io::Result<()> {
        if let Some(mut settings) = self.app_settings()?
            && settings.auto_update.is_some_and(|previous| previous != enabled)
        {
            settings.auto_update = Some(enabled);
            settings.save(&self.paths.settings_dir).map_err(io::Error::other)?;
        }
        Ok(())
    }

    fn check_cancelled(&self) -> io::Result<()> {
        if self.cancel.is_requested() {
            return Err(self.cancel.consume());
        }
        Ok(())
    }

    /// The point of no return: from here on a cancellation is refused. Fails when one was accepted first.
    fn commit(&self) -> io::Result<()> {
        if self.cancel.commit() { Ok(()) } else { Err(self.cancel.consume()) }
    }

    /// Closes a running Lanterna that uses the files the swap will replace. `on_progress` is called
    /// only before the swap; it must not panic.
    fn close_running_app(&self, layout: &Layout, on_progress: &mut dyn FnMut(Progress)) -> io::Result<()> {
        let dir = &self.paths.install_dir;
        let files = match layout {
            Layout::Absent => return Ok(()),
            Layout::Whole => restart::replaceable_files(dir, None)?,
            Layout::Shared { known, .. } => restart::replaceable_files(dir, Some(known))?,
        };
        // Nothing outside the install folder is ever registered.
        if let Some(outside) = files.iter().find(|file| !is_inside(file, dir).unwrap_or(false)) {
            return Err(io::Error::other(format!("{} is outside the install folder", outside.display())));
        }
        restart::close_users(&files, &dir.join(PLAYER), self.close_timeout, &mut || on_progress(Progress::ClosingApp),
            || self.check_cancelled())
    }

    fn install_locked(&self, data: &[u8], options: &InstallOptions, interactive: bool, on_progress: &mut dyn FnMut(Progress))
        -> io::Result<Manifest>
    {
        self.cancel.begin();
        // Before anything is renamed: the updater starts this process with the install folder as its
        // working folder, and that open handle would block the swap and the removal of the old files.
        self.leave_install_dir();
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        self.check_sandbox()?;
        let retire_inno = self.inno_uninstaller()?.is_some();
        self_delete::clean_stale(&self.paths.temp_dir, None);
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
        let files = ownership::write_manifest(stage.path(), &manifest)?;
        let layout = self.inspect_install_dir(&files)?;
        let start = Shortcut::prepare(self.paths.start_menu_dir.join(LINK), dir, true)?;
        let desktop = Shortcut::prepare(self.paths.desktop_dir.join(LINK), dir, options.desktop_shortcut)?;

        self.check_cancelled()?;
        self.close_running_app(&layout, on_progress)?;
        // The folder may have changed while the app was closing: what is ours is decided again.
        let layout = self.inspect_install_dir(&files)?;
        self.check_sandbox()?;
        // Last chance to cancel and the last progress event: the swap below cannot be interrupted,
        // and a callback that panicked after it would leave the old registrations behind.
        // The callback must not panic; a UI should only forward the event through a channel.
        self.commit()?;
        on_progress(Progress::Finishing);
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
        if let Err((error, published_restored)) = self.publish(&entries, [&start, &desktop], finalize) {
            return Err(with_rollback(error, self.roll_back(swap) & published_restored));
        }
        if let Swap::Shared { old_known, .. } = &swap {
            ownership::prune_empty(dir, old_known);
        }

        if retire_inno
            && let Err(error) = self.registry.remove(&Removal::Tree(INNO_KEY.into()))
        {
            log::warn!("Could not remove the previous Inno Setup uninstall entry: {error}");
        }

        self.clean_old();
        notify_associations(&self.registry);
        log::info!("Installed Lanterna {} at {}", manifest.version, dir.display());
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
                    fs::rename(dir, &from).map_err(|error| with_rollback(swap_error(dir, error), true))?;
                    Some(from)
                } else {
                    None
                };
                if let Err(error) = fs::rename(stage, dir) {
                    return Err(with_rollback(swap_error(dir, error), restore_old(dir, old.as_deref())));
                }
                Ok(Swap::Whole { old })
            }
            Layout::Shared { known, owned } => {
                for rel in files {
                    let target = dir.join(rel);
                    ownership::check_ancestors(dir, &target)?;
                    if fs::symlink_metadata(&target).is_ok() && !owned.contains(rel) {
                        return Err(io::Error::new(io::ErrorKind::AlreadyExists,
                            format!("{} already exists and is not part of Lanterna", target.display())));
                    }
                }
                let backup = parent.join(format!("{name}.old-{}", random_id()?));
                fs::create_dir(&backup)?;
                let failed = parent.join(format!("{name}.failed-{}", random_id()?));
                let retired = ownership::retire(dir, &backup, &known).map_err(|error| swap_error(dir, error))?;
                match ownership::place(stage, dir, files, &failed) {
                    Ok(placed) => Ok(Swap::Shared { backup, retired, placed, old_known: known }),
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
                            log::warn!("Could not remove the failed installation {}: {error}", failed.display());
                        }
                        restored
                    }
                    Err(error) => {
                        log::error!("Could not move the failed installation away from {}: {error}", dir.display());
                        false
                    }
                }
            }
            Swap::Shared { backup, retired, placed, .. } => {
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

    fn publish(&self, entries: &[registry::Entry], shortcuts: [&Shortcut; 2], finalize: impl FnOnce() -> io::Result<()>)
        -> Result<(), (io::Error, bool)>
    {
        for (index, shortcut) in shortcuts.iter().enumerate() {
            if let Err(error) = shortcut.apply() {
                let restored = shortcuts[..index].iter().rev().fold(true, |all, applied| applied.restore() & all);
                return Err((error, restored));
            }
        }
        if let Err((error, registry_restored)) = self.registry.register(entries, finalize) {
            let restored = shortcuts.into_iter().rev().fold(registry_restored, |all, shortcut| shortcut.restore() & all);
            return Err((error, restored));
        }
        Ok(())
    }

    pub fn uninstall(&self, options: UninstallOptions) -> io::Result<()> {
        self.uninstall_with_progress(options, &mut |_| {})
    }

    pub fn uninstall_with_progress(&self, options: UninstallOptions, on_progress: &mut dyn FnMut(Progress))
        -> io::Result<()>
    {
        let _lock = operation_lock(&self.paths.temp_dir)?;
        self.uninstall_locked(options, on_progress)
    }

    /// Uninstall for the binary. Started from the install folder, the uninstaller copies itself into
    /// the temporary folder and starts the copy, which waits for this process to exit and then removes
    /// the whole install folder, this executable included.
    pub fn uninstall_running(&self, options: UninstallOptions, args: impl IntoIterator<Item = OsString>,
        wait_handle: Option<usize>) -> io::Result<()>
    {
        if self.prepare_uninstall(args, wait_handle)? {
            self.leave_install_dir();
            self.uninstall(options)?;
        }
        Ok(())
    }

    /// Returns false in the original process when the relocated copy will continue.
    fn prepare_uninstall(&self, args: impl IntoIterator<Item = OsString>, wait_handle: Option<usize>) -> io::Result<bool> {
        if let Some(handle) = wait_handle {
            self_delete::wait_for_exit(handle)?;
            // A running copy cannot delete itself, so each copy removes the old ones, also when the
            // user cancels and nothing else would clean up.
            if let Ok(exe) = std::env::current_exe() {
                self_delete::clean_stale(&self.paths.temp_dir, exe.parent().and_then(Path::file_name));
            }
        } else {
            let current = std::env::current_exe()?.canonicalize()?;
            let installed = self.paths.install_dir.join(UNINSTALLER);
            if installed.canonicalize().is_ok_and(|path| path == current) {
                fs::create_dir_all(&self.paths.temp_dir)?;
                log::info!("Continuing from a copy in {}", self.paths.temp_dir.display());
                let args: Vec<OsString> = args.into_iter().collect();
                log::info!("Arguments for the copy: {args:?}");
                self_delete::relaunch(&current, &self.paths.temp_dir, args)?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn leave_install_dir(&self) {
        // A process whose current folder is the install folder would block its renaming.
        let _ = fs::create_dir_all(&self.paths.temp_dir);
        if let Err(error) = std::env::set_current_dir(&self.paths.temp_dir) {
            log::warn!("Could not leave the install folder: {error}");
        }
    }

    fn uninstall_locked(&self, options: UninstallOptions, on_progress: &mut dyn FnMut(Progress)) -> io::Result<()> {
        self.cancel.begin();
        self.leave_install_dir();
        self.check_sandbox()?;
        let layout = self.inspect_install_dir(&[])?;
        self.check_cancelled()?;
        self.close_running_app(&layout, on_progress)?;
        let layout = self.inspect_install_dir(&[])?;
        self.commit()?;
        on_progress(Progress::Finishing);
        if let Ok(exe) = std::env::current_exe() {
            self_delete::clean_stale(&self.paths.temp_dir, exe.parent().and_then(Path::file_name));
        }
        let dir = &self.paths.install_dir;
        let (parent, name) = self.install_location();
        let removed = match layout {
            Layout::Absent => Removed::Nothing,
            Layout::Whole => {
                let removed = parent.join(format!("{name}.old-{}", random_id()?));
                fs_ops::retry_busy(|| fs::rename(dir, &removed)).map_err(|error| swap_error(dir, error))?;
                Removed::Whole(removed)
            }
            Layout::Shared { known, .. } => {
                let backup = parent.join(format!("{name}.old-{}", random_id()?));
                fs::create_dir(&backup)?;
                let retired = ownership::retire(dir, &backup, &known).map_err(|error| swap_error(dir, error))?;
                Removed::Shared { backup, retired, known }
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
                Removed::Shared { backup, retired, .. } => {
                    keep_or_remove(&retired, &backup);
                }
                Removed::Nothing => {}
            }
            return Err(error);
        }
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
        notify_associations(&self.registry);
        log::info!("Uninstalled Lanterna from {}", dir.display());
        data_error.map_or(Ok(()), Err)
    }

    fn inspect_install_dir(&self, payload: &[String]) -> io::Result<Layout> {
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
        Ok(if scan.foreign { Layout::Shared { known: scan.known, owned } } else { Layout::Whole })
    }

    /// The uninstaller files of Lanterna's own Inno install in this folder: the key must be
    /// registered for this folder and its `UninstallString` must name an `unins###.exe` inside it.
    fn inno_uninstaller(&self) -> io::Result<Option<std::collections::BTreeSet<String>>> {
        if !self.registered_here(INNO_KEY)? {
            return Ok(None);
        }
        let Some(Value::String(command)) = self.registry.get(INNO_KEY, "UninstallString")? else {
            log::warn!("The Inno Setup entry has no UninstallString: its uninstaller is left alone");
            return Ok(None);
        };
        let found = ownership::inno_uninstaller(&command, &self.paths.install_dir);
        if found.is_none() {
            log::warn!("The Inno Setup uninstaller {command} is not in the install folder: it is left alone");
        }
        Ok(found)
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

    /// Removes the `.old-` and `.failed-` leftovers of earlier operations. Best effort and never
    /// fatal: an antivirus scan, the search indexer or a process that is still exiting may hold a
    /// file for a moment, so each leftover is retried for a short while. What stays locked is
    /// logged and retried by the next setup or uninstall.
    fn clean_old(&self) {
        let (parent, name) = self.install_location();
        let mut pending = match leftovers(parent, name) {
            Ok(list) => list,
            Err(error) => {
                log::warn!("Could not look for old files in {}: {error}", parent.display());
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
            let left = pending.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ");
            log::warn!("Old files will be retried on the next setup or uninstall: {left}: {error}");
        }
    }
}

fn leftovers(parent: &Path, name: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if !parent.try_exists()? {
        return Ok(found);
    }
    let prefixes = [format!("{name}.old-"), format!("{name}.failed-")];
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let file_name = entry.file_name();
        if let Some(id) = file_name.to_str().and_then(|name| prefixes.iter().find_map(|prefix| name.strip_prefix(prefix.as_str())))
            && id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
            && directory_exists(&entry.path()).unwrap_or(false)
        {
            found.push(entry.path());
        }
    }
    Ok(found)
}

enum Layout {
    Absent,
    /// Empty, or every entry is provably Lanterna's: the folder may be swapped as a whole.
    Whole,
    /// Holds other files too: only the known Lanterna files may be replaced or removed.
    Shared { known: Vec<String>, owned: Owned },
}

enum Swap {
    Whole { old: Option<PathBuf> },
    Shared { backup: PathBuf, retired: Retired, placed: Placed, old_known: Vec<String> },
}

enum Removed {
    Nothing,
    Whole(PathBuf),
    Shared { backup: PathBuf, retired: Retired, known: Vec<String> },
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len()).filter(|head| head.eq_ignore_ascii_case(prefix)).map(|_| &text[prefix.len()..])
}

/// An absolute path without `\\?\` and `\\?\UNC\` prefixes. Device paths and other verbatim
/// forms are refused, as they would slip past the comparisons made on ordinary paths.
pub(crate) fn normalize(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let Some(text) = absolute.to_str() else { return Ok(absolute) };
    let plain = if let Some(rest) = strip_prefix_ignore_case(text, r"\\?\UNC\") {
        if rest.starts_with(r"?\") || rest.starts_with(r".\") {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Unsupported path: {text}")));
        }
        format!(r"\\{rest}")
    } else if let Some(rest) = strip_prefix_ignore_case(text, r"\\?\") {
        let drive = rest.as_bytes();
        if drive.len() < 3 || !drive[0].is_ascii_alphabetic() || drive[1] != b':' || drive[2] != b'\\' {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Unsupported path: {text}")));
        }
        rest.to_owned()
    } else if text.starts_with(r"\\.\") {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Device paths are not allowed: {text}")));
    } else {
        return Ok(absolute);
    };
    // Dots are resolved again now that the path is no longer verbatim.
    let result = std::path::absolute(plain)?;
    let left = result.to_string_lossy();
    if left.starts_with(r"\\?\") || left.starts_with(r"\\.\") {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Unsupported path: {text}")));
    }
    Ok(result)
}

pub(crate) fn path_key(path: &Path) -> io::Result<PathBuf> {
    Ok(PathBuf::from(normalize(path)?.to_string_lossy().to_uppercase()))
}

pub(crate) fn is_inside(path: &Path, root: &Path) -> io::Result<bool> {
    Ok(path_key(path)?.starts_with(path_key(root)?))
}

/// Deletes the backup only when every file in it went back; otherwise keeps it and says where.
fn keep_or_remove(retired: &Retired, backup: &Path) -> bool {
    if retired.restore() {
        if let Err(error) = remove_dir(backup) {
            log::warn!("Could not remove {}: {error}", backup.display());
        }
        true
    } else {
        log::error!("Some Lanterna files could not be restored. Look in {}", backup.display());
        false
    }
}

fn swap_error(dir: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("Could not swap {}. Close Lanterna and retry: {error}", dir.display()))
}

fn restore_old(dir: &Path, old: Option<&Path>) -> bool {
    if let Some(old) = old
        && let Err(error) = fs::rename(old, dir)
    {
        log::error!("Could not restore {} from {}: {error}", dir.display(), old.display());
        return false;
    }
    true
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

    fn restore(&self) -> bool {
        let result = if self.previous.is_some() {
            fs::rename(self.stage.as_ref().unwrap().path().join("previous.lnk"), &self.path)
        } else if self.create {
            missing_ok(fs::remove_file(&self.path))
        } else {
            Ok(())
        };
        if let Err(error) = result {
            log::error!("Could not restore {}: {error}", self.path.display());
            return false;
        }
        true
    }
}
