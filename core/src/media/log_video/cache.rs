//! The generated hooks on disk. mpv reads a hook from a file, so each one is written once, named after
//! its contents, in a folder inside the player's data folder. Writes are atomic, so a second instance
//! never reads half a file, and old files are pruned.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::common::util::{fnv1a64, sweep_stale_tmp, write_atomic};
use crate::error::Result;

/// Folder name inside the data folder.
pub const FOLDER: &str = "log-shaders";
/// Hooks kept; the least recently written go first.
pub const KEEP: usize = 12;

/// A temporary file older than this is a leftover of a write that never finished.
const STALE_TMP: Duration = Duration::from_secs(600);

/// Writes `text` (if not already there) and returns its path. `active` are the hooks mpv uses now: they
/// are never pruned.
pub fn store(data_dir: &Path, text: &str, active: &[&Path]) -> Result<PathBuf> {
    let dir = data_dir.join(FOLDER);
    let path = dir.join(format!("{:016x}.glsl", fnv1a64(text.as_bytes())));
    // A file of the right name was written whole by an earlier call (the rename is atomic), unless a
    // user edited it: a wrong length is rewritten.
    let present = std::fs::metadata(&path).is_ok_and(|m| m.len() == text.len() as u64);
    if !present {
        write_atomic(&path, text.as_bytes())?;
    }
    sweep_stale_tmp(&dir, STALE_TMP);
    prune(&dir, &path, active);
    Ok(path)
}

fn prune(dir: &Path, keep: &Path, active: &[&Path]) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = read
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "glsl"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() <= KEEP {
        return;
    }
    files.sort();
    let excess = files.len() - KEEP;
    for (_, path) in files
        .into_iter()
        .filter(|(_, p)| p != keep && !active.contains(&p.as_path()))
        .take(excess)
    {
        let _ = std::fs::remove_file(path);
    }
}
