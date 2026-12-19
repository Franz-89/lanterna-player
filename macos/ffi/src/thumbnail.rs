use std::path::Path;
use std::sync::Arc;

use lanterna_core as lc;

use crate::*;

/// Produces and caches JPEG thumbnails on its own libmpv instance.
#[derive(uniffi::Object)]
pub struct ThumbnailGenerator {
    inner: lc::ThumbnailGenerator,
}

#[uniffi::export]
impl ThumbnailGenerator {
    #[uniffi::constructor]
    pub fn new(libmpv_path: String, cache_dir: String) -> Res<Arc<ThumbnailGenerator>> {
        // dlopen is reference counted: this shares the library with any Player.
        let lib = lc::engine::mpv::MpvLib::load(Path::new(&libmpv_path))?;
        let inner = lc::ThumbnailGenerator::new(lib, Path::new(&cache_dir))?;
        Ok(Arc::new(ThumbnailGenerator { inner }))
    }

    /// Path of the JPEG for the frame at `secs`, generating it when it is not cached.
    pub fn thumbnail_at(&self, path: String, secs: f64) -> Res<String> {
        Ok(path_string(
            &self.inner.thumbnail_at(Path::new(&path), secs)?,
        ))
    }

    /// Path of the JPEG cover art of an audio file, extracting it when it is not cached. `None` for
    /// video files and for audio files without a cover.
    pub fn cover_art(&self, path: String) -> Res<Option<String>> {
        Ok(self
            .inner
            .cover_art(Path::new(&path))?
            .map(|p| path_string(&p)))
    }

    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}
