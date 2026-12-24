//! The files a session needs while it is open: the hooks mpv reads and the original of a file that was
//! overwritten. Each session has a folder of its own under `<cache>/edit`, held by a lock on a file in
//! it, so a folder a dead process left is told from one in use.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const HELD: &str = "in-use";
/// A folder younger than this may be one another player is just making.
const YOUNG: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(in super::super) struct Folder {
    path: PathBuf,
    /// Its lock says the folder is in use; released before the folder is removed.
    held: Option<File>,
}

fn root(cache: &Path) -> PathBuf {
    cache.join("edit")
}

impl Folder {
    pub(in super::super) fn create(cache: &Path) -> std::io::Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let stamp = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_millis());
        let path = root(cache).join(format!("{}-{n}-{stamp}", std::process::id()));
        fs::create_dir_all(&path)?;
        let mut folder = Self { path, held: None };
        let held = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.path.join(HELD))?;
        // A file system without locks does not keep anyone from editing.
        if let Err(e) = held.lock() {
            log::warn!("cannot lock {}: {e}", folder.path.display());
        }
        folder.held = Some(held);
        Ok(folder)
    }

    pub(in super::super) fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.held = None;
        if let Err(e) = fs::remove_dir_all(&self.path) {
            log::warn!("cannot remove {}: {e}", self.path.display());
        }
    }
}

/// Removes the folders of sessions whose process ended without closing them.
pub(in super::super) fn sweep(cache: &Path) {
    sweep_older(cache, YOUNG);
}

fn sweep_older(cache: &Path, age: Duration) {
    let Ok(entries) = fs::read_dir(root(cache)) else {
        return;
    };
    for folder in entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let in_use = OpenOptions::new()
            .write(true)
            .open(folder.join(HELD))
            .is_ok_and(|held| held.try_lock().is_err());
        let old = fs::metadata(&folder)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|e| e >= age));
        if old && !in_use {
            let _ = fs::remove_dir_all(&folder);
        }
    }
    // Only when nothing is left in it.
    let _ = fs::remove_dir(root(cache));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_goes_with_its_session_and_a_leftover_at_the_next_start() {
        let cache = tempfile::tempdir().unwrap();
        let open = Folder::create(cache.path()).unwrap();
        fs::write(open.file("hook.glsl"), "x").unwrap();
        let left = root(cache.path()).join("1-0-0");
        fs::create_dir_all(&left).unwrap();
        fs::write(left.join(HELD), "").unwrap();
        fs::write(left.join("hook.glsl"), "x").unwrap();

        sweep(cache.path());
        assert!(left.exists(), "just made: its player may not hold it yet");
        sweep_older(cache.path(), Duration::ZERO);
        assert!(!left.exists(), "nobody holds it");
        assert!(open.file("hook.glsl").exists(), "in use");

        let path = open.path.clone();
        drop(open);
        assert!(!path.exists());
        sweep(cache.path());
        assert!(!root(cache.path()).exists());
        sweep(cache.path());
    }
}
