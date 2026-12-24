//! The decision of a resumed download, with no I/O so that every downloader (the HTTPS one of Linux
//! and macOS, the WinHTTP one of Windows) applies the same rule: the partial file is continued only
//! when the server really sent the bytes that follow it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What to do with the answer to a request for `Range: bytes=<offset>-`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    /// `206` that continues exactly at the offset and ends at the end of the file: append the body to
    /// the partial file.
    Append,
    /// `200`: the server ignored the range and sends the whole file; truncate the partial file and
    /// write the body from the start.
    FromStart,
    /// The body cannot be used (a `206` for other bytes, `416`, or any other status): drop the partial
    /// file and ask again without a range.
    Refetch,
}

/// `(first, last, total)` of a `Content-Range: bytes <first>-<last>/<total>` value; the total is
/// `None` for `*`.
pub fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let (first, last) = range.trim().split_once('-')?;
    let total = match total.trim() {
        "*" => None,
        t => Some(t.parse().ok()?),
    };
    Some((first.trim().parse().ok()?, last.trim().parse().ok()?, total))
}

/// Decides what the answer to a ranged request means. `offset` is the length of the partial file
/// (the request carried `Range: bytes=<offset>-`), `total` the size of the whole file as pinned.
/// With `offset == 0` no range is sent, so only `200` makes sense.
pub fn resume_decision(
    offset: u64,
    status: u16,
    content_range: Option<&str>,
    total: u64,
) -> Resume {
    match status {
        200 => Resume::FromStart,
        206 if offset > 0 => match content_range.and_then(parse_content_range) {
            Some((first, last, known))
                if first == offset
                    && last.checked_add(1) == Some(total)
                    && known.is_none_or(|t| t == total) =>
            {
                Resume::Append
            }
            _ => Resume::Refetch,
        },
        _ => Resume::Refetch,
    }
}

/// The partial file of a download of `dest` whose content must hash to `sha256`: always the same
/// name for the same pinned file, so that a later attempt finds it, and another name for another
/// file, so that the bytes of one version are never continued with the bytes of another.
pub fn part_path(dest: &Path, sha256: &[u8; 32]) -> PathBuf {
    let mut name: OsString = dest.as_os_str().to_owned();
    name.push(".");
    for byte in &sha256[..8] {
        name.push(format!("{byte:02x}"));
    }
    name.push(".part");
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_values_are_parsed() {
        assert_eq!(
            parse_content_range("bytes 5-10/11"),
            Some((5, 10, Some(11)))
        );
        assert_eq!(parse_content_range("bytes 5-10/*"), Some((5, 10, None)));
        assert_eq!(parse_content_range("bytes */11"), None);
        assert_eq!(parse_content_range("items 5-10/11"), None);
        assert_eq!(parse_content_range("bytes a-b/c"), None);
    }

    #[test]
    fn only_a_206_that_continues_the_partial_file_to_its_end_is_appended() {
        let d = |o, s, r| resume_decision(o, s, r, 11);
        assert_eq!(d(5, 206, Some("bytes 5-10/11")), Resume::Append);
        assert_eq!(d(5, 206, Some("bytes 5-10/*")), Resume::Append);
        assert_eq!(d(5, 206, Some("bytes 4-10/11")), Resume::Refetch);
        assert_eq!(d(5, 206, Some("bytes 5-9/11")), Resume::Refetch);
        assert_eq!(d(5, 206, Some("bytes 5-10/12")), Resume::Refetch);
        assert_eq!(d(5, 206, None), Resume::Refetch);
        assert_eq!(d(0, 206, Some("bytes 0-10/11")), Resume::Refetch);
        assert_eq!(d(5, 200, None), Resume::FromStart);
        assert_eq!(d(5, 416, None), Resume::Refetch);
        assert_eq!(d(5, 500, None), Resume::Refetch);
    }

    #[test]
    fn the_partial_file_has_a_name_that_depends_on_the_target_and_its_hash() {
        let mut a = [0u8; 32];
        a[0] = 0xab;
        a[7] = 0x01;
        let mut b = a;
        b[7] = 0x02;
        assert_eq!(
            part_path(Path::new("/m/model.gguf"), &a),
            Path::new("/m/model.gguf.ab00000000000001.part")
        );
        assert_ne!(
            part_path(Path::new("/m/model.gguf"), &a),
            part_path(Path::new("/m/model.gguf"), &b)
        );
        // Bytes past the eighth are not in the name: the final hash check covers them.
        let mut c = a;
        c[20] = 9;
        assert_eq!(
            part_path(Path::new("/m/model.gguf"), &a),
            part_path(Path::new("/m/model.gguf"), &c)
        );
    }
}
