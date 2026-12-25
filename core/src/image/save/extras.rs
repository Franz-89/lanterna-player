//! What a file carries besides its picture, colour and EXIF, that is kept when it is plain text
//! or plain data: captions, keywords and comments, and the physical size of a PNG.

use super::Dropped;
use super::jpeg_in::Headers;
use super::photoshop;
use crate::image::convert::png_out::Ancillary;

/// The most comment and text bytes kept.
const MAX_TEXT: usize = 256 * 1024;
/// A JPEG comment segment holds at most this many bytes.
pub(super) const MAX_COMMENT: usize = 65_535 - 2;

/// What goes into the new file besides the picture, the profile, the EXIF block and the XMP packet.
#[derive(Default)]
pub(crate) struct Extras {
    /// The APP13 payload of a JPEG with the IPTC data.
    pub(in crate::image) iptc: Option<Vec<u8>>,
    /// The comments of a JPEG, one segment each.
    pub(in crate::image) comments: Vec<Vec<u8>>,
    /// The text chunks and the physical size of a PNG.
    pub(in crate::image) png: Ancillary,
    /// What was found and is not kept.
    pub(in crate::image) lost: Vec<Dropped>,
}

impl Extras {
    /// The extras of the JPEG whose header segments are `headers`.
    pub(in crate::image) fn of_jpeg(headers: &mut Headers) -> Self {
        let mut extras = Self::default();
        let found = photoshop::find(headers.photoshop.iter().map(Vec::as_slice));
        let mut left_out = found.left_out;
        if let Some(iptc) = found.iptc {
            extras.iptc = photoshop::payload(&iptc);
            left_out |= extras.iptc.is_none();
        }
        let mut total = 0;
        for comment in std::mem::take(&mut headers.comments) {
            total += comment.len();
            if total <= MAX_TEXT && comment.len() <= MAX_COMMENT {
                extras.comments.push(comment);
            } else {
                extras.lost.push(Dropped::Comments);
            }
        }
        if headers.overflow {
            extras.lost.push(Dropped::Comments);
        }
        if left_out {
            extras.lost.push(Dropped::Iptc);
        }
        extras.lost.dedup();
        extras
    }

    /// Whether any room is left for a text, which is worth looking at before it is unpacked.
    pub(super) fn has_room(used: usize) -> bool {
        used < MAX_TEXT
    }

    /// Room for one more text of `len` bytes.
    pub(super) fn text_fits(used: &mut usize, len: usize) -> bool {
        *used += len;
        *used <= MAX_TEXT
    }
}
