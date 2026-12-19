//! The cover pictures MPRIS clients show: made in a cache folder and cleaned up.

use super::*;

pub(super) fn cache_dir() -> PathBuf {
    glib::user_cache_dir().join("Lanterna").join("mpris")
}

/// Makes the picture with a short-lived generator (as the Mac does), so no extra player stays
/// around. Runs on a worker thread.
pub(super) fn make_art(
    libmpv: &Path,
    dir: &Path,
    file: &Path,
    secs: f64,
    token: u64,
) -> Result<PathBuf, String> {
    let lib = MpvLib::load(libmpv).map_err(|e| e.to_string())?;
    let generator = ThumbnailGenerator::new(lib, dir).map_err(|e| e.to_string())?;
    let out = generator
        .thumbnail_at(file, secs)
        .map_err(|e| e.to_string());
    generator.shutdown();
    claim(dir, &out?, token)
}

/// Makes a picture the generator cached in `cache` this request's own: renamed to a name no other
/// request uses, so a late worker for the same file can never delete the one now announced. A
/// picture outside the cache (a cover image beside the music) is the user's file: returned as it is.
pub(super) fn claim(cache: &Path, picture: &Path, token: u64) -> Result<PathBuf, String> {
    let (Ok(root), Ok(real)) = (cache.canonicalize(), picture.canonicalize()) else {
        return Ok(picture.to_path_buf());
    };
    if !real.starts_with(&root) {
        return Ok(picture.to_path_buf());
    }
    let own = real.with_file_name(format!("art-{}-{token}.jpg", std::process::id()));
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
    token: u64,
) -> Result<Option<PathBuf>, String> {
    let lib = MpvLib::load(libmpv).map_err(|e| e.to_string())?;
    let generator = ThumbnailGenerator::new(lib, dir).map_err(|e| e.to_string())?;
    let out = generator.cover_art(file).map_err(|e| e.to_string());
    generator.shutdown();
    out?.map(|picture| claim(dir, &picture, token)).transpose()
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
