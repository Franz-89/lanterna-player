//! A still WebP decoded by libwebp.

use crate::image::convert::check_dimensions;
use crate::image::edit::{PixelBuf, Samples};

/// The VP8L stream of a WebP (`WebPBitstreamFeatures::format`), whose header only hints at
/// transparency.
const LOSSLESS: i32 = 2;

/// The pixels as they are stored, RGB or RGBA; `None` when libwebp does not decode them or
/// `data` is an animation.
#[allow(unsafe_code)]
pub(super) fn decode(data: &[u8]) -> Option<PixelBuf> {
    use libwebp_sys as w;
    let mut features = std::mem::MaybeUninit::<w::WebPBitstreamFeatures>::uninit();
    // SAFETY: `data` is read within its length, and `features` is filled when the call says so.
    let features = unsafe {
        let status = w::WebPGetFeatures(data.as_ptr(), data.len(), features.as_mut_ptr());
        if status != w::VP8StatusCode::VP8_STATUS_OK {
            return None;
        }
        features.assume_init()
    };
    if features.has_animation != 0 {
        return None;
    }
    let width = u32::try_from(features.width).ok()?;
    let height = u32::try_from(features.height).ok()?;
    check_dimensions(width, height).ok()?;
    let clear = features.has_alpha != 0 || features.format == LOSSLESS;
    let channels = if clear { 4 } else { 3 };
    let stride = width as usize * channels;
    let size = stride.checked_mul(height as usize)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size).ok()?;
    out.resize(size, 0);
    let stride = i32::try_from(stride).ok()?;
    // SAFETY: `out` holds `height` rows of `stride` bytes.
    let done = unsafe {
        let decode = if clear {
            w::WebPDecodeRGBAInto
        } else {
            w::WebPDecodeRGBInto
        };
        !decode(data.as_ptr(), data.len(), out.as_mut_ptr(), size, stride).is_null()
    };
    if !done {
        return None;
    }
    PixelBuf::new(width, height, channels, Samples::Eight(out)).ok()
}
