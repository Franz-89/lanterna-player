//! Where the gain map of a JPEG or HEIC photo is, and what it is applied with.

use std::fs::File;
use std::path::{Path, PathBuf};

use super::colour::{join_profile, matrix_of_primaries, matrix_to_bt2020};
use super::params::{
    GainMapParams, ISO_NAMESPACE, apple_numbers, from_apple, from_hdrgm, from_iso,
};
use super::{GainMapSource, MapPlace, mpf};
use crate::common::xmp::items_after_primary;
use crate::image::format::{ImageFormat, format_of_path};
use crate::image::heif::{self, PictureColours};
use crate::image::meta::{Budget, ImageMeta, JpegParts, read_jpeg_parts};

/// Pictures looked at as the gain map: a phone's file holds one.
const MAX_CANDIDATES: usize = 4;
/// Semantic of the gain map in the directory of Google's container.
const GAIN_MAP_SEMANTIC: &str = "GainMap";

/// The gain map of the JPEG or HEIC at `path`, whose metadata is `meta` (read once by the caller).
/// `None` for a photo without one, one whose base is the HDR picture, and anything unreadable or
/// inconsistent. Every read is bounded. Never panics.
pub fn find_gain_map(path: &Path, meta: &ImageMeta) -> Option<GainMapSource> {
    find_gain_map_in(path, format_of_path(path)?, meta)
}

/// [`find_gain_map`] in a file whose content is of `format`, whatever its extension.
pub(crate) fn find_gain_map_in(
    path: &Path,
    format: ImageFormat,
    meta: &ImageMeta,
) -> Option<GainMapSource> {
    let find = || find(path, format, meta);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(find)).unwrap_or(None)
}

/// Whether the JPEG at `path` holds, in its index of pictures, pictures that are neither its gain
/// map nor a small copy of itself (a depth map, the second view of a 3D photo, a burst frame).
/// Every read is bounded. Never panics.
pub fn has_other_pictures(path: &Path, meta: &ImageMeta) -> bool {
    format_of_path(path).is_some_and(|format| has_other_pictures_in(path, format, meta))
}

/// [`has_other_pictures`] in a file whose content is of `format`, whatever its extension.
pub(crate) fn has_other_pictures_in(path: &Path, format: ImageFormat, meta: &ImageMeta) -> bool {
    let others = || others(path, format, meta);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(others)).unwrap_or(false)
}

fn others(path: &Path, format: ImageFormat, meta: &ImageMeta) -> bool {
    if format != ImageFormat::Jpeg {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    let mut budget = Budget::new(len);
    let primary = read_jpeg_parts(&mut file, &mut budget, 0);
    let gain_map = find(path, format, meta).and_then(|g| match g.place {
        MapPlace::Jpeg { offset, .. } => Some(offset),
        MapPlace::Heif { .. } => None,
    });
    primary
        .app2
        .iter()
        .filter(|(_, data)| data.starts_with(b"MPF\0"))
        .flat_map(|(at, data)| mpf::typed(data, *at))
        .any(|(start, size, kind)| {
            start > 0
                && start.checked_add(size).is_some_and(|e| e <= len)
                && !mpf::is_preview(kind)
                && Some(start) != gain_map
        })
}

fn find(path: &Path, format: ImageFormat, meta: &ImageMeta) -> Option<GainMapSource> {
    match format {
        ImageFormat::Jpeg => find_in_jpeg(path, meta),
        ImageFormat::Heif => find_in_heif(path, meta),
        _ => None,
    }
}

/// An iPhone's: an auxiliary picture that its `auxC` property names, with Apple's numbers.
fn find_in_heif(path: &Path, meta: &ImageMeta) -> Option<GainMapSource> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let map = heif::apple_gain_map(&mut file, len)?;
    Some(GainMapSource {
        path: PathBuf::from(path),
        place: MapPlace::Heif {
            item: map.item,
            size: map.size,
            coded: map.coded,
        },
        params: apple_numbers(&meta.xmp, meta.apple_headroom)?,
        to_bt2020: match map.colours {
            PictureColours::Profile(icc) => matrix_to_bt2020(Some(&icc)),
            PictureColours::Primaries(code) => matrix_of_primaries(code),
        },
    })
}

fn find_in_jpeg(path: &Path, meta: &ImageMeta) -> Option<GainMapSource> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut budget = Budget::new(len);
    let primary = read_jpeg_parts(&mut file, &mut budget, 0);
    let mut candidates: Vec<(u64, u64)> = primary
        .app2
        .iter()
        .filter(|(_, data)| data.starts_with(b"MPF\0"))
        .flat_map(|(at, data)| mpf::pictures(data, *at))
        .collect();
    for packet in &meta.xmp {
        candidates.extend(
            items_after_primary(packet, len)
                .into_iter()
                .filter(|(semantic, ..)| *semantic == Some(GAIN_MAP_SEMANTIC))
                .map(|(_, start, len)| (start, len)),
        );
    }
    let mut seen = Vec::new();
    for (start, size) in candidates {
        let inside = start > 0 && size > 0 && start.checked_add(size).is_some_and(|e| e <= len);
        if !inside || seen.contains(&start) || seen.len() >= MAX_CANDIDATES {
            continue;
        }
        seen.push(start);
        let starts_a_jpeg = budget
            .read_at(&mut file, start, 3)
            .is_some_and(|head| head == [0xFF, 0xD8, 0xFF]);
        if !starts_a_jpeg {
            continue;
        }
        let parts = read_jpeg_parts(&mut file, &mut budget, start);
        let Some(params) = params_of(&parts, meta) else {
            continue;
        };
        // A picture that is the HDR one already needs nothing from its map.
        if params.base_is_hdr {
            return None;
        }
        let icc = join_profile(
            primary
                .app2
                .iter()
                .map(|(_, data)| data.as_slice())
                .filter(|data| data.starts_with(b"ICC_PROFILE\0")),
        );
        return Some(GainMapSource {
            path: PathBuf::from(path),
            place: MapPlace::Jpeg {
                offset: start,
                len: size,
            },
            params,
            to_bt2020: matrix_to_bt2020(icc.as_deref()),
        });
    }
    None
}

/// The numbers the gain map picture `parts` holds, from the first place that has them.
fn params_of(parts: &JpegParts, meta: &ImageMeta) -> Option<GainMapParams> {
    parts
        .app2
        .iter()
        .find_map(|(_, data)| from_iso(data.strip_prefix(ISO_NAMESPACE)?))
        .or_else(|| from_hdrgm(&parts.xmp))
        .or_else(|| from_apple(&parts.xmp, meta.apple_headroom))
}
