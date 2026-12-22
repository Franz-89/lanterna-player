//! HEIF and AVIF motion photos (Google, Samsung): the clip is the content of a top-level `mpvd` box.

use std::io::{Read, Seek};

use super::Budget;
use crate::video360::projection::box_header;

/// `(offset, len)` of the content of the first `mpvd` box.
pub(super) fn find<R: Read + Seek>(r: &mut R, budget: &mut Budget) -> Option<(u64, u64)> {
    let len = budget.len();
    let mut pos = 0;
    while budget.item() {
        let header = box_header(r, pos, len, len)?;
        if header.end() > len {
            return None;
        }
        if &header.kind == b"mpvd" {
            return Some((header.content(), header.end() - header.content()));
        }
        pos = header.end();
    }
    None
}
