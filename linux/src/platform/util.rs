//! Small helpers shared by the modules (mirrors the parts of windows/src/platform/util.rs that are not Win32).

/// `mm:ss`, or `h:mm:ss` from one hour on. Negative and non-finite values show as zero.
pub use lanterna_core::common::time_format::format_clock as fmt_time;
/// `m:ss`, or `h:mm:ss` from one hour on (no leading zero on the largest unit).
pub use lanterna_core::common::time_format::format_clock_compact as fmt_bar_time;

/// The size of a picture as it is shown: width and height swap for a quarter turn (`rotation` in
/// degrees clockwise).
pub fn rotated_size(size: (u32, u32), rotation: u32) -> (u32, u32) {
    if matches!(rotation % 360, 90 | 270) {
        (size.1, size.0)
    } else {
        size
    }
}

#[cfg(test)]
mod tests;
