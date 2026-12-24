//! Pictures whose file says they are mirrored (EXIF orientations 2, 4, 5 and 7).
//!
//! mpv's `gpu-next` output turns the pixels as the orientation says but makes the mirror last, on the
//! part of the window the picture covers: a zoomed or moved picture shows the wrong part, a capture has
//! no mirror and the hooks of the photo editor get one too many. A filter flips the rows of the picture
//! before any output sees it, which leaves mpv only the turn.
//!
//! The filter is in mpv's global list like the one of the log colours: a list of the file alone would
//! bring the old one of the log colours back when the file ends.

use super::*;

const FILTER_LABEL: &str = "@lanterna-mirror";
const FILTER: &str = "@lanterna-mirror:vflip";

impl FileCtx {
    /// The picture of the file is stored as a mirror image.
    pub(super) fn is_mirrored(&self) -> bool {
        self.image
            .is_some_and(|s| crate::image::orientation::is_mirrored(s.orientation))
    }
}

impl Shared {
    /// Puts the filter in or takes it out, for the picture (or the clip of one) that comes on screen.
    pub(super) fn flip_rows(&self, on: bool) {
        let mut flipped = lock(&self.rows_flipped);
        if *flipped == on {
            return;
        }
        let command = if on {
            ["vf", "add", FILTER]
        } else {
            ["vf", "remove", FILTER_LABEL]
        };
        match self.mpv.command(&command) {
            Ok(_) => *flipped = on,
            Err(e) => log::warn!("cannot change the filter of a mirrored picture: {e}"),
        }
    }
}
