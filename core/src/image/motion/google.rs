//! Google's motion photos: the XMP packet says how long the clip is, counted from the end of the
//! file.

use super::ImageMeta;
use crate::common::xmp::{items_after_primary, value};

/// `(offset, len)` of the clip in a file of `file_len` bytes, as its XMP says: the items after the
/// primary picture follow it in order, so the clip is found from the end; the older format gives
/// its offset from the end directly.
pub(super) fn find(meta: &ImageMeta, file_len: u64) -> Option<(u64, u64)> {
    meta.xmp.iter().find_map(|packet| {
        if value(packet, "GCamera:MotionPhoto") == Some("1")
            && let Some(found) = items_after_primary(packet, file_len)
                .into_iter()
                .find(|(semantic, ..)| *semantic == Some("MotionPhoto"))
                .filter(|(.., len)| *len > 0)
        {
            return Some((found.1, found.2));
        }
        if value(packet, "GCamera:MicroVideo") == Some("1") {
            let len: u64 = value(packet, "GCamera:MicroVideoOffset")?.parse().ok()?;
            if len > 0
                && let Some(start) = file_len.checked_sub(len)
            {
                return Some((start, len));
            }
        }
        None
    })
}
