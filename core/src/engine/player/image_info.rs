//! The rows of the information panel of the loaded picture, read from its original file.

use super::*;
use crate::image::{ImageFormat, InfoFacts, InfoRow, info_rows, meta};

impl Player {
    /// The rows an information panel shows for the loaded picture, `None` while no picture is loaded
    /// or another file loaded during the reading. It reads the original file (not the converted
    /// copy mpv shows) and nothing is locked while it does: call it on a worker.
    pub fn image_info(&self) -> Result<Option<Vec<InfoRow>>> {
        let s = self.alive()?;
        let (online, source, generation, sniffed, size) = {
            let f = lock(&s.file);
            if !f.loaded || !f.is_image() {
                return Ok(None);
            }
            let size = {
                let view = lock(&s.image_view);
                (view.is_image && view.generation == f.generation)
                    .then_some(view.image_size)
                    .flatten()
            };
            (
                f.address.is_some(),
                f.source_path(),
                f.generation,
                f.image,
                size,
            )
        };
        // A picture from an address has no file to read: only what the player knows.
        let path = (!online)
            .then(|| source.or_else(|| s.mpv.get_property_string("path").ok()))
            .flatten()
            .map(PathBuf::from);
        let facts = InfoFacts {
            file_name: path
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned()),
            format: sniffed.map(|s| s.format),
            // A drawing has no size in pixels: this one would be that of our rendering.
            size: size
                .filter(|_| sniffed.is_none_or(|s| s.format != ImageFormat::Svg))
                .map(|(w, h)| (w.round() as u32, h.round() as u32))
                .filter(|(w, h)| *w > 0 && *h > 0),
            file_size: path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len()),
            frames: sniffed.filter(|s| s.animated).and_then(|s| s.frame_count),
            exif: path.as_deref().map(meta::read).unwrap_or_default().exif,
        };
        let rows = info_rows(&facts);
        let f = lock(&s.file);
        Ok((f.loaded && f.generation == generation).then_some(rows))
    }
}
