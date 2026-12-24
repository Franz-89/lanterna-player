//! A `.blend` file opens through the Blender that is installed: Blender is started without a window
//! and writes the scene, with its modifiers applied, as a GLB file; that file is loaded like any
//! glTF and kept in the cache. The file is untrusted: Blender runs without scripts of the file, and
//! never reads or writes the user's own configuration.
//!
//! Finding Blender, running it (cancel, time and size limits) and the cache live here; deciding when to
//! run it and what to show while it works is the player's (`engine/player/blend_open.rs`).

mod find;
mod memory;
mod notice;
mod run;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::common::file_cache;
use crate::common::util::{file_key, sweep_stale_tmp};
use crate::error::{CoreError, Result};

pub(crate) use find::sandboxed;
pub(crate) use memory::default_limit as memory_limit;
pub use notice::{ModifierNotice, NoticeReason, modifier_notice};
pub(crate) use run::Failure;

/// Bumped whenever what the script asks of the exporter changes, so older results are made again.
pub(crate) const CONVERTER_VERSION: u32 = 1;
/// Longest Blender may work on one file.
pub(crate) const TIME_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How long the app keeps "Blender is preparing this file" on screen: past the longest run, so the
/// notice is gone only when the open ends (the app takes it away then).
pub const PREPARING_HOLD: Duration = Duration::from_secs(5 * 60 + 30);
/// Biggest GLB Blender may write; a run that goes past it is stopped.
pub(crate) const OUTPUT_LIMIT: u64 = 1 << 30;
/// Biggest `.blend` file given to Blender.
pub(crate) const INPUT_LIMIT: u64 = 1 << 30;
/// Maximum total size of the converted models.
const MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Converted models untouched for this long are dropped on the next conversion.
const MAX_FOLDER_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
/// Leftover temporary files older than this are swept before writing a new one.
const STALE_TMP_AGE: Duration = Duration::from_secs(10 * 60);
/// How long a lookup of the installed Blender is trusted.
const LOOKUP_TTL: Duration = Duration::from_secs(30);

/// A way to start Blender. Made by the platform lookup, or by a test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlenderCommand {
    program: PathBuf,
    /// The Flatpak application that holds Blender, when the program is `flatpak`.
    flatpak: Option<String>,
    /// What makes a result of this Blender differ from another's: its version and where it is.
    identity: String,
}

/// How the player looks for Blender when a `.blend` file opens, when it is not on this system's usual
/// places: a test gives its own.
#[derive(Clone)]
pub struct BlenderLookup(Arc<dyn Fn() -> Option<BlenderCommand> + Send + Sync>);

impl BlenderLookup {
    pub fn new(find: impl Fn() -> Option<BlenderCommand> + Send + Sync + 'static) -> Self {
        BlenderLookup(Arc::new(find))
    }

    pub(crate) fn find(&self) -> Option<BlenderCommand> {
        (self.0)()
    }
}

impl std::fmt::Debug for BlenderLookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BlenderLookup")
    }
}

impl BlenderCommand {
    /// A Blender program at an absolute path.
    pub fn of_program(program: PathBuf) -> Self {
        Self::new(program, None)
    }

    pub(crate) fn new(program: PathBuf, flatpak: Option<String>) -> Self {
        let meta = std::fs::metadata(&program).ok();
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let size = meta.map_or(0, |m| m.len());
        let version = find::version_of(&program);
        let identity = format!(
            "{}|{flatpak:?}|{version:?}|{size}|{mtime}",
            program.display()
        );
        BlenderCommand {
            program,
            flatpak,
            identity,
        }
    }

    pub(crate) fn program(&self) -> &Path {
        &self.program
    }

    /// `(major, minor)` of this Blender when its install says.
    pub(crate) fn version(&self) -> Option<(u32, u32)> {
        find::version_of(&self.program)
    }
}

/// The Blender installed on this system, looked up again at most every half minute.
pub fn installed() -> Option<BlenderCommand> {
    static LAST: Mutex<Option<(Instant, Option<BlenderCommand>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, found)) = last.as_ref()
        && at.elapsed() < LOOKUP_TTL
    {
        return found.clone();
    }
    let found = find::find();
    *last = Some((Instant::now(), found.clone()));
    found
}

/// Whether `path` names a Blender file.
pub fn is_blend_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("blend"))
}

/// The folders of a model in the cache: `<cache>/models/<file key>`.
fn models_root(cache: &Path) -> PathBuf {
    cache.join("models")
}

/// Where the GLB made from `source` by `blender` is kept, and where a note is kept that the run failed
/// (so a file Blender cannot read is not tried again every time it opens).
pub(crate) struct Slot {
    pub(crate) dir: PathBuf,
    pub(crate) glb: PathBuf,
    failed: PathBuf,
    key: String,
    root: PathBuf,
}

impl Slot {
    pub(crate) fn of(cache: &Path, source: &Path, blender: &BlenderCommand) -> Result<Slot> {
        let key = file_key(source)?;
        let root = models_root(cache);
        let dir = root.join(&key);
        let who = format!("{:016x}", fnv(blender.identity.as_bytes()));
        Ok(Slot {
            glb: dir.join(format!("blend-{CONVERTER_VERSION}-{who}.glb")),
            failed: dir.join(format!("blend-{CONVERTER_VERSION}-{who}.failed")),
            dir,
            key,
            root,
        })
    }

    /// The GLB when it is there; its time is moved up so the pruning keeps it.
    pub(crate) fn cached(&self) -> Option<PathBuf> {
        if !self.glb.is_file() {
            return None;
        }
        touch(&self.glb);
        Some(self.glb.clone())
    }

    /// Blender failed on this file before (with this Blender).
    pub(crate) fn known_to_fail(&self) -> bool {
        self.failed.is_file() || store_misses().contains(&self.glb)
    }

    /// The Store Blender made no output that can be found: remembered until the app ends, not on disk
    /// (a later version of the Store app may write where it can be found).
    pub(crate) fn note_store_miss(&self) {
        store_misses().insert(self.glb.clone());
    }

    pub(crate) fn note_failure(&self, why: &str) {
        if std::fs::create_dir_all(&self.dir).is_ok() {
            let _ = std::fs::write(&self.failed, why);
        }
    }

    pub(crate) fn forget(&self) {
        let _ = std::fs::remove_file(&self.glb);
    }

    /// Prunes the cache of models, keeping this folder.
    pub(crate) fn prune(&self) {
        file_cache::prune(
            &self.root,
            MAX_CACHE_BYTES,
            MAX_FOLDER_AGE,
            SystemTime::now(),
            Some(&self.key),
        );
    }
}

/// The outputs of the Store Blender that could not be found, in this run of the app.
fn store_misses() -> std::sync::MutexGuard<'static, std::collections::HashSet<PathBuf>> {
    static MISSES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    MISSES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// What a run needs.
pub(crate) struct Job<'a> {
    pub(crate) blender: &'a BlenderCommand,
    pub(crate) source: &'a Path,
    pub(crate) slot: &'a Slot,
    pub(crate) cancel: &'a AtomicBool,
    pub(crate) timeout: Duration,
    pub(crate) output_limit: u64,
    /// Most memory, in bytes, the run and everything it starts may use.
    pub(crate) memory_limit: u64,
}

/// Runs Blender on `job.source` and moves its GLB to the slot. The error says why not; a run that was
/// cancelled leaves nothing behind.
pub(crate) fn convert(job: &Job) -> std::result::Result<PathBuf, Failure> {
    let slot = job.slot;
    std::fs::create_dir_all(&slot.dir).map_err(|e| Failure::Io(e.to_string()))?;
    sweep_stale_tmp(&slot.dir, STALE_TMP_AGE);
    sweep_stale_homes(&slot.dir);
    let temp = crate::common::util::temp_path(&slot.dir.join("blend"));
    let made = run::run(job, &temp);
    if let Err(e) = made {
        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_dir(&slot.dir);
        // Only a failure that is about the file is remembered: a run that was too long, too big, too
        // hungry, cancelled, or that could not start says nothing of what Blender makes of the file.
        if e.is_about_the_file() {
            slot.note_failure(&e.to_string());
        } else if matches!(e, Failure::StoreOutput) {
            slot.note_store_miss();
        }
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&temp, &slot.glb) {
        let _ = std::fs::remove_file(&temp);
        // Another instance may have finished the same file meanwhile.
        if !slot.glb.is_file() {
            return Err(Failure::Io(e.to_string()));
        }
    }
    slot.prune();
    Ok(slot.glb.clone())
}

/// Removes the folders of runs that ended without cleaning up (the process was killed).
fn sweep_stale_homes(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .file_name()
            .to_string_lossy()
            .starts_with(run::HOME_PREFIX)
            && entry
                .metadata()
                .ok()
                .filter(|m| m.is_dir())
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age >= STALE_TMP_AGE);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether the `.blend` file at `path` (its `bytes` are given), or a library it links, names a network
/// path, or cannot be looked into: Windows would contact the server when Blender opens such a file.
pub(crate) fn names_network_paths(path: &Path, bytes: &[u8]) -> bool {
    super::blend::links_network_path(path, bytes)
}

/// The format a scene made from the GLB Blender wrote is shown as.
pub(crate) fn scene_format() -> super::ModelFormat {
    super::ModelFormat::Blend
}

/// The error a run that could not give a model is reported as when nothing else can open the file.
impl From<Failure> for CoreError {
    fn from(f: Failure) -> Self {
        match f {
            Failure::Cancelled => CoreError::Cancelled,
            other => CoreError::InvalidModel(other.to_string()),
        }
    }
}

fn touch(path: &Path) {
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The arguments of a run, in the order Blender takes them: what is set before anything is read, the
/// script that watches the parent (when there is one) before the file is, then the file, the script
/// that writes the model, and the output after `--`.
pub(crate) fn blender_arguments(
    blender: &BlenderCommand,
    input: &Path,
    watch: Option<&Path>,
    script: &Path,
    output: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-b".into(),
        "--factory-startup".into(),
        "--disable-autoexec".into(),
    ];
    // The extension repositories of 4.2 and later can reach the network; nothing here may. An older
    // Blender does not know the option and takes it for a file to open (the run then ends with an
    // error), so it is given only when the version is known to be 4.2 or later. The script also turns
    // online access off, and it is off in the factory settings.
    if blender.version().is_some_and(|v| v >= (4, 2)) {
        args.push("--offline-mode".into());
    }
    args.extend(["--python-exit-code".into(), "3".into()]);
    if let Some(watch) = watch {
        args.extend(["-P".into(), watch.into()]);
    }
    args.push(input.into());
    args.push("-P".into());
    args.push(script.into());
    args.push("--".into());
    args.push(output.into());
    args
}

#[cfg(test)]
mod tests;
