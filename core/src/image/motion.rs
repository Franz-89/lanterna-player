//! Motion photos: a still with a short clip, inside the file (Google, Samsung) or in a `.mov`
//! beside it (an iPhone's Live Photo). Only the places where the clip is looked for are read, each
//! inside the limits of [`Budget`], and a clip is believed only when it starts with an `ftyp` box.

use std::fs::File;
use std::io::{Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use super::format::{ImageFormat, format_of_path};
use super::meta::{Budget, ImageMeta};

mod apple;
mod google;
mod heif;
mod samsung;
#[cfg(test)]
mod tests;

pub use apple::{clip_belongs_to, photos_beside};

/// Where the clip of a motion photo is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotionSource {
    /// Bytes `offset..offset + len` of the photo's own file.
    Embedded { offset: u64, len: u64 },
    /// A file of its own (the `.mov` of a Live Photo).
    Sidecar(PathBuf),
}

impl MotionSource {
    /// What mpv is given to open the clip of the photo at `path`: a slice of the file, or the
    /// sidecar itself.
    pub fn url(&self, path: &Path) -> String {
        match self {
            Self::Embedded { offset, len } => {
                format!("slice://{offset}-{}@{}", offset + len, path.display())
            }
            Self::Sidecar(clip) => clip.display().to_string(),
        }
    }
}

/// Whether [`find_motion`] looks at files like `path` (by extension).
pub fn applies_to(path: &Path) -> bool {
    matches!(
        format_of_path(path),
        Some(ImageFormat::Jpeg | ImageFormat::Heif | ImageFormat::Avif)
    )
}

/// The clip of the photo at `path`, whose metadata is `meta` (read once by the caller). `None` for
/// a photo without one and for anything unreadable or inconsistent. Never panics.
pub fn find_motion(path: &Path, meta: &ImageMeta) -> Option<MotionSource> {
    find_motion_in(path, format_of_path(path)?, meta)
}

/// [`find_motion`] in a file whose content is of `format`, whatever its extension.
pub(crate) fn find_motion_in(
    path: &Path,
    format: ImageFormat,
    meta: &ImageMeta,
) -> Option<MotionSource> {
    catch_unwind(AssertUnwindSafe(|| find(path, format, meta))).unwrap_or(None)
}

fn find(path: &Path, format: ImageFormat, meta: &ImageMeta) -> Option<MotionSource> {
    let mut file = File::open(path).ok()?;
    let mut budget = Budget::new(file.metadata().ok()?.len());
    let inside = match format {
        ImageFormat::Jpeg => google::find(meta, budget.len())
            .or_else(|| samsung::find(&mut file, &mut budget))
            .and_then(|(offset, len)| clip_in(&mut file, &mut budget, offset, len)),
        ImageFormat::Heif | ImageFormat::Avif => heif::find(&mut file, &mut budget)
            .and_then(|(offset, len)| clip_in(&mut file, &mut budget, offset, len)),
        _ => None,
    };
    inside.or_else(|| apple::find(path, meta).map(MotionSource::Sidecar))
}

/// The clip at `offset..offset + len` of `r`, if the range is inside the file and holds a movie.
fn clip_in<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    offset: u64,
    len: u64,
) -> Option<MotionSource> {
    let end = offset.checked_add(len)?;
    (len >= 12 && end <= budget.len() && starts_a_movie(r, budget, offset))
        .then_some(MotionSource::Embedded { offset, len })
}

/// Whether the bytes at `pos` are a box of the kind `ftyp`.
fn starts_a_movie<R: Read + Seek>(r: &mut R, budget: &mut Budget, pos: u64) -> bool {
    budget
        .read_at(r, pos, 8)
        .is_some_and(|head| &head[4..8] == b"ftyp")
}
