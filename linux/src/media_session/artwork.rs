//! The cover pictures MPRIS clients show: made in a cache folder and cleaned up.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::*;

pub(super) fn cache_dir() -> PathBuf {
    glib::user_cache_dir().join("Lanterna").join("mpris")
}

/// How long a request waits before it starts: a file skipped over in the meantime never starts a
/// generator at all.
const DEBOUNCE: Duration = Duration::from_millis(800);
/// How many pictures stay in the cache folder; the oldest go first.
const KEPT: usize = 16;

/// Runs the picture jobs one at a time, the latest file winning, and remembers what it made.
pub(super) struct ArtGate {
    /// The request that counts; an older one finds this changed and gives up.
    latest: AtomicU64,
    debounce: Duration,
    /// The pictures made so far, oldest first: the key of the file and the picture (`None`: the
    /// file has no cover). Held while a job runs, so only one runs at a time.
    made: Mutex<VecDeque<(String, Option<PathBuf>)>>,
}

impl ArtGate {
    pub(super) fn new() -> Arc<ArtGate> {
        Self::waiting(DEBOUNCE)
    }

    pub(super) fn waiting(debounce: Duration) -> Arc<ArtGate> {
        Arc::new(ArtGate {
            latest: AtomicU64::new(0),
            debounce,
            made: Mutex::new(VecDeque::new()),
        })
    }

    /// `generation` is the request that counts now.
    pub(super) fn supersede(&self, generation: u64) {
        self.latest.store(generation, Ordering::SeqCst);
    }

    fn current(&self, generation: u64) -> bool {
        self.latest.load(Ordering::SeqCst) == generation
    }

    /// The picture of `file` (`None`: it has no cover), from what was made before or by `make`,
    /// which starts a generator. `None` as well when a newer request took over, which is not an
    /// error. Blocks: not for the window thread.
    pub(super) fn picture(
        &self,
        generation: u64,
        file: &Path,
        kind: &str,
        make: impl FnOnce(&str) -> Result<Option<PathBuf>, String>,
    ) -> Result<Option<PathBuf>, String> {
        std::thread::sleep(self.debounce);
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if !self.current(generation) {
            return Ok(None);
        }
        let key = art_key(file, kind);
        if let Some((_, picture)) = made.iter().find(|(k, _)| *k == key)
            && picture.as_ref().is_none_or(|p| p.is_file())
        {
            return Ok(picture.clone());
        }
        let picture = make(&key)?;
        made.retain(|(k, _)| *k != key);
        made.push_back((key, picture.clone()));
        while made.len() > KEPT {
            if let Some((_, Some(old))) = made.pop_front() {
                remove_art(&old, picture.as_deref());
            }
        }
        Ok(picture)
    }
}

/// Names a file's picture: the path, its size and time of change, and what is asked of it.
fn art_key(file: &Path, kind: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    file.hash(&mut hasher);
    kind.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(file) {
        meta.len().hash(&mut hasher);
        meta.modified().ok().hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

/// Makes the picture with a short-lived generator (as the Mac does), so no extra player stays
/// around. Runs on a worker thread.
pub(super) fn make_art(
    libmpv: &Path,
    dir: &Path,
    file: &Path,
    secs: f64,
    key: &str,
) -> Result<PathBuf, String> {
    let lib = MpvLib::load(libmpv).map_err(|e| e.to_string())?;
    let generator = ThumbnailGenerator::new(lib, dir).map_err(|e| e.to_string())?;
    let out = generator
        .thumbnail_at(file, secs)
        .map_err(|e| e.to_string());
    generator.shutdown();
    claim(dir, &out?, key)
}

/// Makes a picture the generator cached in `cache` this file's own: renamed to a name for `key`,
/// so a picture made for another file is never the one announced. A picture outside the cache (a
/// cover image beside the music) is the user's file: returned as it is.
pub(super) fn claim(cache: &Path, picture: &Path, key: &str) -> Result<PathBuf, String> {
    let (Ok(root), Ok(real)) = (cache.canonicalize(), picture.canonicalize()) else {
        return Ok(picture.to_path_buf());
    };
    if !real.starts_with(&root) {
        return Ok(picture.to_path_buf());
    }
    let own = real.with_file_name(format!("art-{key}.jpg"));
    std::fs::rename(&real, &own).map_err(|e| e.to_string())?;
    Ok(own)
}

/// Finds the cover of a music file (embedded, or an image beside it) with a short-lived generator.
/// An embedded cover is written into `dir`; a folder image is named where it is. Runs on a worker
/// thread. `None` when the file has no cover.
pub(super) fn make_cover(
    libmpv: &Path,
    dir: &Path,
    file: &Path,
    key: &str,
) -> Result<Option<PathBuf>, String> {
    let lib = MpvLib::load(libmpv).map_err(|e| e.to_string())?;
    let generator = ThumbnailGenerator::new(lib, dir).map_err(|e| e.to_string())?;
    let out = generator.cover_art(file).map_err(|e| e.to_string());
    generator.shutdown();
    out?.map(|picture| claim(dir, &picture, key)).transpose()
}

/// Removes every picture (dot-folders are a generator's work area while it runs).
pub(super) fn clean_cache() {
    let Ok(entries) = std::fs::read_dir(cache_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with('.') {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Deletes one picture this service made, unless it is `keep`. Only a plain file that really lies
/// inside the cache (symbolic links and `..` resolved) is ever removed; a cover image beside the
/// music, or any folder, is never touched. The picture's folder goes too once it is empty.
pub(super) fn remove_art(picture: &Path, keep: Option<&Path>) {
    remove_art_in(&cache_dir(), picture, keep);
}

pub(super) fn remove_art_in(cache: &Path, picture: &Path, keep: Option<&Path>) {
    if keep == Some(picture) {
        return;
    }
    let (Ok(root), Ok(real)) = (cache.canonicalize(), picture.canonicalize()) else {
        return;
    };
    if real == root || !real.starts_with(&root) || !real.is_file() {
        return;
    }
    let _ = std::fs::remove_file(&real);
    if let Some(dir) = real.parent().filter(|d| *d != root) {
        // Fails (and keeps it) when anything else is still in there.
        let _ = std::fs::remove_dir(dir);
    }
}
