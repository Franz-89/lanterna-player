//! Tells which files of an install folder belong to Lanterna, so a shared folder is never wiped.
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs_ops::{is_reparse_point, remove_dir, retry_busy};
use crate::payload;

pub(crate) const MANIFEST_FILE: &str = "install-manifest.json";

/// Files of an Inno Setup install of Lanterna 0.2.0 (it has no manifest), apart from its uninstaller.
const INNO_FILES: [&str; 3] = ["lanterna.exe", "libmpv-2.dll", "third-party-notices.txt"];

const PRODUCT: &str = "Lanterna";
const SCHEMA: u32 = 1;
const UNINSTALLER_FILE: &str = "lanterna-uninstall.exe";
const PLAYER_FILE: &str = "lanterna.exe";

#[derive(Deserialize, Serialize)]
struct InstallManifest {
    product: String,
    schema: u32,
    version: String,
    files: Vec<String>,
}

fn read_manifest(dir: &Path) -> Option<InstallManifest> {
    let bytes = fs::read(dir.join(MANIFEST_FILE)).ok()?;
    let manifest: InstallManifest = serde_json::from_slice(&bytes).ok()?;
    (manifest.product == PRODUCT && manifest.schema == SCHEMA).then_some(manifest)
}

pub(crate) fn installed_version(dir: &Path) -> Option<String> {
    read_manifest(dir).map(|manifest| manifest.version)
}

/// Writes `install-manifest.json` into a staged folder. Returns every relative path that belongs to
/// the install, the manifest included.
pub(crate) fn write_manifest(dir: &Path, payload: &payload::Manifest) -> io::Result<Vec<String>> {
    let mut files: Vec<String> = payload
        .files
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    let manifest = InstallManifest {
        product: PRODUCT.into(),
        schema: SCHEMA,
        version: payload.version.clone(),
        files: files.clone(),
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?;
    fs::write(dir.join(MANIFEST_FILE), json)?;
    files.push(MANIFEST_FILE.to_owned());
    Ok(files)
}

/// The set of relative paths (lowercase, `/` separated) known to be ours.
pub(crate) enum Owned {
    /// A valid manifest written by this installer.
    Manifest(BTreeSet<String>),
    /// An Inno Setup install registered for this very folder, with the names (lowercase) of
    /// its own uninstaller files. Another program's `unins000.*` in the same folder is not ours.
    Inno(BTreeSet<String>),
    /// Lanterna files without a trustworthy manifest: only these file names.
    Names(BTreeSet<String>),
    /// Nothing in the folder is ours.
    Nothing,
}

impl Owned {
    /// A manifest tagged as Lanterna's, or `None` when it is missing, corrupt or foreign.
    pub(crate) fn from_manifest(dir: &Path) -> Option<Self> {
        let manifest = read_manifest(dir)?;
        Some(Self::Manifest(
            manifest
                .files
                .iter()
                .map(|file| file.to_lowercase())
                .collect(),
        ))
    }

    /// Top-level Lanterna file names, plus the payload's own names when known.
    pub(crate) fn names(payload: &[String]) -> Self {
        Self::Names(
            payload
                .iter()
                .map(|file| file.to_lowercase())
                .chain([PLAYER_FILE.to_owned(), UNINSTALLER_FILE.to_owned()])
                .collect(),
        )
    }

    pub(crate) fn contains(&self, rel: &str) -> bool {
        let key = rel.to_lowercase();
        match self {
            Self::Nothing => false,
            Self::Manifest(files) => {
                key == MANIFEST_FILE || key == UNINSTALLER_FILE || files.contains(&key)
            }
            Self::Names(names) => names.contains(&key),
            Self::Inno(uninstaller) => {
                INNO_FILES.contains(&key.as_str())
                    || key.starts_with("licenses/")
                    || uninstaller.contains(&key)
            }
        }
    }
}

/// Rejects a target below `dir` when an existing ancestor is a junction, symlink or file.
pub(crate) fn check_ancestors(dir: &Path, target: &Path) -> io::Result<()> {
    let mut ancestors: Vec<&Path> = target
        .ancestors()
        .skip(1)
        .take_while(|path| *path != dir)
        .collect();
    ancestors.reverse();
    for path in ancestors {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() && !is_reparse_point(&meta) => {}
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} is not a plain folder",
                    path.display()
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(crate) struct Scan {
    pub known: Vec<String>,
    /// Something in the folder is not ours (or cannot be proven to be).
    pub foreign: bool,
}

pub(crate) fn scan(dir: &Path, owned: &Owned) -> io::Result<Scan> {
    let mut scan = Scan {
        known: Vec::new(),
        foreign: false,
    };
    walk(dir, "", owned, &mut scan)?;
    Ok(scan)
}

fn walk(dir: &Path, prefix: &str, owned: &Owned, scan: &mut Scan) -> io::Result<()> {
    let mut empty = true;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        empty = false;
        let Ok(name) = entry.file_name().into_string() else {
            scan.foreign = true;
            continue;
        };
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let meta = fs::symlink_metadata(entry.path())?;
        if is_reparse_point(&meta) {
            scan.foreign = true;
        } else if meta.is_dir() {
            walk(&entry.path(), &rel, owned, scan)?;
        } else if owned.contains(&rel) {
            scan.known.push(rel);
        } else {
            scan.foreign = true;
        }
    }
    // An empty subfolder is not listed anywhere, so it is not provably ours.
    if empty && !prefix.is_empty() {
        scan.foreign = true;
    }
    Ok(())
}

/// Files moved out of the install folder into a backup folder, so they can be put back.
#[derive(Default)]
pub(crate) struct Retired(Vec<(PathBuf, PathBuf)>);

/// Moves the known files into `backup`. On failure everything is put back and, only if that
/// worked completely, the backup folder is removed.
pub(crate) fn retire(dir: &Path, backup: &Path, known: &[String]) -> io::Result<Retired> {
    let mut done = Retired::default();
    for rel in known {
        let (from, to) = (dir.join(rel), backup.join(rel));
        let moved = check_ancestors(dir, &from)
            .and_then(|()| fs::create_dir_all(to.parent().unwrap()))
            .and_then(|()| retry_busy(|| fs::rename(&from, &to)));
        match moved {
            Ok(()) => done.0.push((from, to)),
            Err(error) => {
                if done.restore() {
                    let _ = remove_dir(backup);
                } else {
                    log::error!("Some files stay in {}", backup.display());
                }
                return Err(error);
            }
        }
    }
    Ok(done)
}

impl Retired {
    /// Returns whether every file is back in place.
    pub(crate) fn restore(&self) -> bool {
        let mut all = true;
        for (from, to) in self.0.iter().rev() {
            let result =
                fs::create_dir_all(from.parent().unwrap()).and_then(|()| fs::rename(to, from));
            if let Err(error) = result {
                all = false;
                log::error!(
                    "Could not restore {} from {}: {error}",
                    from.display(),
                    to.display()
                );
            }
        }
        all
    }
}

/// Removes folders left empty by the given files, never the install folder itself.
pub(crate) fn prune_empty(dir: &Path, rels: &[String]) {
    for rel in rels {
        let mut current = dir.join(rel).parent().map(Path::to_path_buf);
        while let Some(path) = current {
            if path == dir || fs::remove_dir(&path).is_err() {
                break;
            }
            current = path.parent().map(Path::to_path_buf);
        }
    }
}

#[derive(Default)]
pub(crate) struct Placed {
    files: Vec<(PathBuf, String)>,
    dirs: Vec<PathBuf>,
}

impl Placed {
    /// Moves the placed files into `failed` instead of deleting them in place.
    pub(crate) fn rollback(&self, failed: &Path) -> bool {
        let mut restored = true;
        for (file, rel) in self.files.iter().rev() {
            let target = failed.join(rel);
            let moved = fs::create_dir_all(target.parent().unwrap())
                .and_then(|()| fs::rename(file, &target));
            if let Err(error) = moved {
                restored = false;
                log::error!("Could not move {} away: {error}", file.display());
            }
        }
        for dir in self.dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
        restored
    }
}

/// Moves staged files into the install folder one by one, never replacing anything.
pub(crate) fn place(
    stage: &Path,
    dir: &Path,
    files: &[String],
    failed: &Path,
) -> io::Result<Placed> {
    let mut placed = Placed::default();
    for rel in files {
        let to = dir.join(rel);
        let result = (|| {
            check_ancestors(dir, &to)?;
            let parent = to.parent().unwrap();
            let mut missing = Vec::new();
            let mut path = parent;
            while !path.try_exists()? {
                missing.push(path.to_path_buf());
                path = path
                    .parent()
                    .ok_or_else(|| io::Error::other("no parent folder"))?;
            }
            fs::create_dir_all(parent)?;
            placed.dirs.extend(missing.into_iter().rev());
            if fs::symlink_metadata(&to).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} already exists", to.display()),
                ));
            }
            fs::rename(stage.join(rel), &to)?;
            placed.files.push((to, rel.clone()));
            Ok(())
        })();
        if let Err(error) = result {
            return Err(crate::with_rollback(error, placed.rollback(failed)));
        }
    }
    Ok(placed)
}

/// The uninstaller of Lanterna's Inno install and its companion files (lowercase names), taken from
/// the `UninstallString` of the Inno key. `None` when it is missing or not an `unins###.exe` that
/// sits directly in `dir`.
pub(crate) fn inno_uninstaller(command: &str, dir: &Path) -> Option<BTreeSet<String>> {
    let command = command.trim();
    let path = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.get(..command.to_ascii_lowercase().find(".exe")? + 4)?,
    };
    let path = Path::new(path);
    if !path.is_absolute() || crate::path_key(path.parent()?).ok()? != crate::path_key(dir).ok()? {
        return None;
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let stem = name.strip_suffix(".exe")?;
    let digits = stem.strip_prefix("unins")?;
    if digits.len() != 3 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(
        [
            format!("{stem}.exe"),
            format!("{stem}.dat"),
            format!("{stem}.msg"),
        ]
        .into_iter()
        .collect(),
    )
}
