//! Pictures: which still image files are looked at for a panorama, and how they are read.
//!
//! A panorama picture says so in its XMP packet ([`xmp::parse_gpano`]); an Insta360 photo (`.insp`)
//! is two fisheye circles side by side in a JPEG that ends with the camera's trailer, like an `.insv`.

use super::*;
use crate::image::{ImageFormat, format_of_path, meta};

/// Whether a file with this extension can hold an XMP packet that [`meta::read`] reads: the
/// containers it walks. Other pictures (BMP, GIF, ...) are never opened for detection.
fn holds_xmp(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Jpeg
            | ImageFormat::Png
            | ImageFormat::Webp
            | ImageFormat::Avif
            | ImageFormat::Heif
            | ImageFormat::Tiff
            | ImageFormat::JpegXl
            | ImageFormat::Raw
    )
}

/// Whether [`detect_picture`] looks at files like `path` (by extension).
pub(super) fn applies_to_picture(path: &Path) -> bool {
    format_of_path(path).is_some_and(holds_xmp)
}

/// The Insta360 photo extension: a JPEG with two fisheye circles side by side.
fn is_insp(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("insp"))
}

/// Whether a picture of this size has the shape of two circles side by side (2:1, give or take a
/// few percent).
fn is_two_to_one((w, h): (u32, u32)) -> bool {
    h > 0 && (f64::from(w) / f64::from(h) - 2.0).abs() <= 0.1
}

/// The spherical picture the file at `path` is, `None` for an ordinary picture and for anything
/// unreadable. Reads the metadata blocks of the file, never the pixels. A stitched panorama named
/// `.insp` is described by its own XMP; without it the file is the camera's two circles.
pub(super) fn detect_picture(path: &Path) -> Option<Projection> {
    detect_in(path, &meta::read(path))
}

/// [`detect_picture`] for a file whose metadata `meta` was read already.
pub(super) fn detect_in(path: &Path, meta: &meta::ImageMeta) -> Option<Projection> {
    let stitched = meta
        .xmp
        .iter()
        .find_map(|packet| xmp::parse_gpano(packet, meta.size));
    if stitched.is_some() || !is_insp(path) {
        return stitched;
    }
    // The nominal lenses are only a guess at the layout: they need the shape to hold.
    meta.size
        .filter(|&size| is_two_to_one(size))
        .map(|_| Projection::dual_fisheye(insp_lenses(path)))
}

/// The lenses of a `.insp` photo: the calibration in the camera's trailer, else the nominal ones.
fn insp_lenses(path: &Path) -> DualFisheye {
    insta360::read_trailer(path)
        .and_then(|t| t.calibration.map(|c| (t.model, c)))
        .map_or_else(
            || DualFisheye::nominal(200.0),
            |(model, c)| DualFisheye::from_calibration(model.as_deref(), &c),
        )
}
