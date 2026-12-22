//! Google's motion photos: the XMP packet says how long the clip is, counted from the end of the
//! file.

use super::ImageMeta;
use crate::common::xmp::value;

/// An item of the `Container:Directory` of the packet.
struct Item<'a> {
    semantic: Option<&'a str>,
    length: u64,
    padding: u64,
}

/// `(offset, len)` of the clip in a file of `file_len` bytes, as its XMP says: the items after the
/// primary picture follow it in order, so the clip is found from the end; the older format gives
/// its offset from the end directly.
pub(super) fn find(meta: &ImageMeta, file_len: u64) -> Option<(u64, u64)> {
    meta.xmp.iter().find_map(|packet| {
        if value(packet, "GCamera:MotionPhoto") == Some("1")
            && let Some(found) = from_items(packet, file_len)
        {
            return Some(found);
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

fn from_items(packet: &str, file_len: u64) -> Option<(u64, u64)> {
    let items: Vec<Item> = packet
        .split("<Container:Item")
        .skip(1)
        .map(|chunk| Item {
            semantic: value(chunk, "Item:Semantic"),
            length: number(chunk, "Item:Length"),
            padding: number(chunk, "Item:Padding"),
        })
        .collect();
    // Everything up to the primary picture is part of the file's head.
    let first_after = items
        .iter()
        .position(|i| i.semantic == Some("Primary"))
        .map_or(1, |at| at + 1);
    let mut end = file_len;
    for item in items.get(first_after..)?.iter().rev() {
        end = end.checked_sub(item.padding)?;
        let start = end.checked_sub(item.length)?;
        if item.semantic == Some("MotionPhoto") {
            return (item.length > 0).then_some((start, item.length));
        }
        end = start;
    }
    None
}

fn number(chunk: &str, name: &str) -> u64 {
    value(chunk, name).and_then(|v| v.parse().ok()).unwrap_or(0)
}
