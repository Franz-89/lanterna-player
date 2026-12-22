//! The URIs of a glTF file: `data:` URIs with base64 payloads and relative file paths.

use std::path::{Path, PathBuf};

use crate::model3d::resource::{self, percent_decode};

/// What a buffer or image URI points at.
pub(super) enum Uri<'a> {
    /// A `data:` URI; the payload is already decoded.
    Data {
        mime: Option<&'a str>,
        bytes: Vec<u8>,
    },
    /// A file next to the glTF file (or below or above it); see [`resource::resolve`].
    File(PathBuf),
    /// Something that is not a data URI or a file name (a web address, an empty name).
    Unsupported,
}

pub(super) fn parse<'a>(uri: &'a str, base_dir: Option<&Path>) -> Result<Uri<'a>, String> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (head, payload) = rest.split_once(',').ok_or("a data URI without a comma")?;
        let mut parts = head.split(';');
        let mime = parts.next().filter(|m| !m.is_empty());
        if !parts.any(|p| p.eq_ignore_ascii_case("base64")) {
            return Err("a data URI that is not base64".into());
        }
        let bytes = base64_decode(payload.as_bytes()).ok_or("invalid base64 in a data URI")?;
        return Ok(Uri::Data { mime, bytes });
    }
    // The escapes go first: `%2F%2Fserver%2Fshare` is a network path like `//server/share`.
    let decoded = percent_decode(uri);
    // A scheme (`http:`, `file:`); a single letter is a Windows drive, which `resolve` handles.
    let first_segment = decoded.split(['/', '\\']).next().unwrap_or("");
    if first_segment.find(':').is_some_and(|i| i > 1) {
        return Ok(Uri::Unsupported);
    }
    Ok(
        match resource::resolve(base_dir.unwrap_or(Path::new("")), &decoded) {
            Some(path) => Uri::File(path),
            None => Uri::Unsupported,
        },
    )
}

const INVALID: u8 = 0xFF;

const fn table() -> [u8; 256] {
    let mut t = [INVALID; 256];
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut i = 0;
    while i < 64 {
        t[alphabet[i] as usize] = i as u8;
        i += 1;
    }
    // The URL-safe alphabet is accepted too.
    t[b'-' as usize] = 62;
    t[b'_' as usize] = 63;
    t
}

static TABLE: [u8; 256] = table();

/// Standard base64, padding optional, ASCII whitespace ignored.
pub(super) fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3 + 3);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for &c in input {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let v = TABLE[c as usize];
        if v == INVALID {
            return None;
        }
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}
