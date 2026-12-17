//! Tells which files of an install folder belong to Lanterna, so a shared folder is never wiped.
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs_ops::is_reparse_point;
use crate::payload;

pub(crate) const MANIFEST_FILE: &str = "install-manifest.json";

/// Files of an Inno Setup install of Lanterna 0.2.0 (it has no manifest).
const INNO_FILES: [&str; 5] =
    ["lanterna.exe", "libmpv-2.dll", "third-party-notices.txt", "unins000.exe", "unins000.dat"];

#[derive(Deserialize, Serialize)]
struct InstallManifest {
    version: String,
    files: Vec<String>,
}

/// Writes `install-manifest.json` into a staged folder. Returns every relative path that belongs to
/// the install, the manifest included.
pub(crate) fn write_manifest(dir: &Path, payload: &payload::Manifest) -> io::Result<Vec<String>> {
    let mut files: Vec<String> = payload.files.iter().map(|entry| entry.path.clone()).collect();
    let manifest = InstallManifest { version: payload.version.clone(), files: files.clone() };
    let json = serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?;
    fs::write(dir.join(MANIFEST_FILE), json)?;
    files.push(MANIFEST_FILE.to_owned());
    Ok(files)
}

/// The set of relative paths (lowercase, `/` separated) known to be ours.
pub(crate) enum Owned {
    Manifest(BTreeSet<String>),
    Inno,
    /// Nothing in the folder is ours.
    Nothing,
}

impl Owned {
    /// Folders without a readable manifest are treated as an Inno install.
    pub(crate) fn load(dir: &Path) -> Self {
        let manifest = fs::read(dir.join(MANIFEST_FILE)).ok()
            .and_then(|bytes| serde_json::from_slice::<InstallManifest>(&bytes).ok());
        match manifest {
            Some(manifest) => Self::Manifest(manifest.files.iter().map(|file| file.to_lowercase()).collect()),
            None => Self::Inno,
        }
    }

    pub(crate) fn contains(&self, rel: &str) -> bool {
        let key = rel.to_lowercase();
        match self {
            Self::Nothing => false,
            _ if key == MANIFEST_FILE => true,
            Self::Manifest(files) => files.contains(&key),
            Self::Inno => INNO_FILES.contains(&key.as_str()) || key.starts_with("licenses/"),
        }
    }
}

pub(crate) struct Scan {
    pub known: Vec<String>,
    /// Something in the folder is not ours (or cannot be proven to be).
    pub foreign: bool,
}

pub(crate) fn scan(dir: &Path, owned: &Owned) -> io::Result<Scan> {
    let mut scan = Scan { known: Vec::new(), foreign: false };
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
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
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

pub(crate) fn retire(dir: &Path, backup: &Path, known: &[String]) -> io::Result<Retired> {
    let mut done = Retired::default();
    for rel in known {
        let (from, to) = (dir.join(rel), backup.join(rel));
        let moved = fs::create_dir_all(to.parent().unwrap()).and_then(|()| fs::rename(&from, &to));
        match moved {
            Ok(()) => done.0.push((from, to)),
            Err(error) => {
                done.restore();
                return Err(error);
            }
        }
    }
    Ok(done)
}

impl Retired {
    pub(crate) fn restore(&self) {
        for (from, to) in self.0.iter().rev() {
            let result = fs::create_dir_all(from.parent().unwrap()).and_then(|()| fs::rename(to, from));
            if let Err(error) = result {
                log::error!("Could not restore {} from {}: {error}", from.display(), to.display());
            }
        }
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
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Placed {
    pub(crate) fn rollback(&self) {
        for file in self.files.iter().rev() {
            if let Err(error) = fs::remove_file(file) && error.kind() != io::ErrorKind::NotFound {
                log::error!("Could not remove {}: {error}", file.display());
            }
        }
        for dir in self.dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

/// Moves staged files into the install folder one by one, never replacing anything.
pub(crate) fn place(stage: &Path, dir: &Path, files: &[String]) -> io::Result<Placed> {
    let mut placed = Placed::default();
    for rel in files {
        let to = dir.join(rel);
        let result = (|| {
            let parent = to.parent().unwrap();
            let mut missing = Vec::new();
            let mut path = parent;
            while !path.try_exists()? {
                missing.push(path.to_path_buf());
                path = path.parent().ok_or_else(|| io::Error::other("no parent folder"))?;
            }
            fs::create_dir_all(parent)?;
            placed.dirs.extend(missing.into_iter().rev());
            if fs::symlink_metadata(&to).is_ok() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} already exists", to.display())));
            }
            fs::rename(stage.join(rel), &to)?;
            placed.files.push(to);
            Ok(())
        })();
        if let Err(error) = result {
            placed.rollback();
            return Err(error);
        }
    }
    Ok(placed)
}
