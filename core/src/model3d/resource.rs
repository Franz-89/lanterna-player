//! The files a model refers to (MTL libraries, textures, glTF buffers): where they may be and how
//! they are read. Models come from the internet, so a name in a file is never trusted.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Largest MTL library read.
pub(crate) const MTL_LIMIT: u64 = 16 << 20;
/// Largest texture image read.
pub(crate) const TEXTURE_LIMIT: u64 = 256 << 20;
/// Largest external glTF buffer read.
pub(crate) const BUFFER_LIMIT: u64 = 2 << 30;

/// True when the text names a place outside the model's folder on some platform: a root, a drive
/// (`C:`), a UNC share or a device path. Windows forms count on every platform, so a model behaves
/// the same wherever it is opened. `name` has its backslashes turned into slashes already.
fn is_rooted(name: &str) -> bool {
    let b = name.as_bytes();
    name.starts_with('/') || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// The file `name` refers to, looked up from `base_dir`.
///
/// `\` is a separator. A relative name may go into subfolders or up with `..`. A name that is
/// absolute, has a drive, a UNC or device prefix or a root is never followed (MTL files often carry
/// the author's own path): only its last component is looked up beside the model. `None` when no
/// usable name is left.
pub(crate) fn resolve(base_dir: &Path, name: &str) -> Option<PathBuf> {
    if name.contains('\0') {
        return None;
    }
    let name = name.replace('\\', "/");
    let rooted = is_rooted(&name);
    // A drive (`C:`, also without a slash after it) goes with the rest of the root.
    let text = match name.as_bytes() {
        [d, b':', ..] if d.is_ascii_alphabetic() => &name[2..],
        _ => &name,
    };
    let mut parts = text.split('/').filter(|p| !p.is_empty() && *p != ".");
    if rooted {
        let last = parts
            .next_back()
            .filter(|p| *p != ".." && !p.contains(':'))?;
        return Some(base_dir.join(last));
    }
    let mut out = base_dir.to_path_buf();
    let mut any = false;
    for part in parts {
        // `name:stream` is an alternate data stream on Windows, and no part may start a drive.
        if cfg!(windows) && part.contains(':') {
            return None;
        }
        out.push(part);
        any = true;
    }
    any.then_some(out)
}

/// Reads a regular file of at most `limit` bytes. Devices, pipes and directories are refused
/// before they are opened where the platform allows, and the size is enforced while reading, so a
/// file that grows (or lies about its size) cannot use more than `limit` bytes of memory.
pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let too_big = || io::Error::new(io::ErrorKind::InvalidData, "the file is too large");
    let not_regular = || io::Error::new(io::ErrorKind::InvalidInput, "not a regular file");
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(not_regular());
    }
    if meta.len() > limit {
        return Err(too_big());
    }
    let file = std::fs::File::open(path)?;
    // The path may have been swapped for something else between the two calls.
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(not_regular());
    }
    let mut out = Vec::with_capacity(usize::try_from(meta.len().min(limit)).unwrap_or(0));
    file.take(limit.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > limit {
        return Err(too_big());
    }
    Ok(out)
}

/// True when `path` is a regular file (existing and not a device, pipe or directory).
pub(crate) fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

/// Decodes `%XX` escapes; bytes that are not valid UTF-8 afterwards become U+FFFD.
pub(crate) fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
