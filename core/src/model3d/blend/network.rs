//! Whether a `.blend` file (or a library it links) names a place on the network. Windows would
//! contact the server when a program opens such a path, so a file that does is never handed to
//! Blender.
//!
//! Only the places where Blender keeps a path are looked at, each at the start of its string:
//! the `char` arrays of 16 bytes or more inside structures the file describes (the file path of an
//! image, a library, a sound), and blocks without a structure (the strings of custom properties,
//! what a `char *` points to). Pictures, floats and other data are never searched, so they cannot
//! be taken for a path.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::super::error::ModelError;
use super::dna::Dna;
use super::file::{self, File};

/// Longest string looked at.
const MAX_STRING: usize = 4096;
/// Shortest `char` array taken for a path.
const MIN_ARRAY: usize = 16;
/// Most files read while following linked libraries (the first one included).
const MAX_FILES: usize = 64;
/// Most unpacked bytes read, all files together.
const MAX_BYTES: usize = 1 << 30;
/// Deepest nesting of structures looked into for text arrays.
const MAX_NEST: usize = 6;

fn separator(b: u8) -> bool {
    b == b'/' || b == b'\\'
}

/// The text up to its first NUL, at most `MAX_STRING` bytes.
fn text(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .take(MAX_STRING)
        .position(|&b| b == 0)
        .unwrap_or(bytes.len().min(MAX_STRING));
    &bytes[..end]
}

fn printable(b: u8) -> bool {
    b >= 0x20 && b != 0x7f
}

/// True when the string is a path on another machine: two separators in any mix at the start
/// (except Blender's own `//name`, relative to the file), a device path, or an address with a
/// scheme that names a host.
pub(crate) fn is_network_path(raw: &[u8]) -> bool {
    let s = text(raw);
    if s.len() >= 2 && separator(s[0]) && separator(s[1]) {
        // `//name` is relative to the file; `//` and a separator is not.
        if s[0] == b'/' && s[1] == b'/' && s.get(2).is_none_or(|&b| !separator(b)) {
            return false;
        }
        let rest = &s[s.iter().position(|&b| !separator(b)).unwrap_or(s.len())..];
        let label_end = rest
            .iter()
            .position(|&b| separator(b))
            .unwrap_or(rest.len());
        let label = &rest[..label_end];
        // Something that is not text is not a path (random data starts with two separators now
        // and then).
        if label.is_empty() || !label.iter().all(|&b| printable(b)) {
            return false;
        }
        // `\\?\C:\x` is a local path in the long form; `\\?\UNC\server` is not local.
        if label == b"?" {
            let after = &rest[label_end..];
            let after = &after[after
                .iter()
                .position(|&b| !separator(b))
                .unwrap_or(after.len())..];
            return after.len() >= 3 && after[..3].eq_ignore_ascii_case(b"UNC");
        }
        return true;
    }
    scheme_with_host(s)
}

/// `http://host/..`, `smb://host/..`, `file://host/..` (not `file:///path`).
fn scheme_with_host(s: &[u8]) -> bool {
    let Some(at) = s.windows(3).position(|w| w == b"://") else {
        return false;
    };
    if at == 0 || at > 8 {
        return false;
    }
    let scheme = s[..at].to_ascii_lowercase();
    if !matches!(
        scheme.as_slice(),
        b"http" | b"https" | b"ftp" | b"ftps" | b"smb" | b"sftp" | b"file"
    ) {
        return false;
    }
    let host_start = at + 3;
    let host: &[u8] = &s[host_start..];
    let end = host
        .iter()
        .position(|&b| separator(b))
        .unwrap_or(host.len());
    let host = &host[..end];
    !host.is_empty()
        && !host.eq_ignore_ascii_case(b"localhost")
        && host.iter().all(|&b| printable(b))
}

/// The offsets of the text arrays of a structure, structures inside it included.
fn text_arrays(dna: &Dna, index: usize, base: usize, nest: usize, out: &mut Vec<usize>) {
    let Some(st) = dna.structs.get(index) else {
        return;
    };
    for f in &st.fields {
        if out.len() >= 1024 {
            return;
        }
        if f.char_array && f.size >= MIN_ARRAY {
            out.push(base + f.offset);
        } else if let Some(inner) = f.struct_index
            && nest < MAX_NEST
        {
            let each = dna.structs[inner].size;
            if each == 0 {
                continue;
            }
            for k in 0..(f.size / each).min(8) {
                text_arrays(dna, inner, base + f.offset + k * each, nest + 1, out);
            }
        }
    }
}

/// What a file says about paths: whether one is on the network, and the libraries it links.
pub(crate) struct Paths {
    pub network: bool,
    pub libraries: Vec<Vec<u8>>,
}

/// Looks at every place of the file that holds a path.
pub(crate) fn scan(file: &File) -> Paths {
    let mut paths = Paths {
        network: false,
        libraries: Vec::new(),
    };
    let mut arrays: Vec<Option<Vec<usize>>> = vec![None; file.dna.structs.len()];
    for block in &file.blocks {
        if matches!(&block.code, b"DNA1" | b"ENDB" | b"TEST" | b"REND") {
            continue;
        }
        let bytes = file.block_bytes(block);
        let index = block.sdna as usize;
        if index == 0 || index >= file.dna.structs.len() {
            // A block without a structure: one string at its start.
            if is_network_path(bytes) {
                paths.network = true;
            }
            continue;
        }
        let size = file.dna.structs[index].size;
        if size == 0 {
            continue;
        }
        let offsets = arrays[index].get_or_insert_with(|| {
            let mut out = Vec::new();
            text_arrays(&file.dna, index, 0, 0, &mut out);
            out
        });
        let is_library = file.dna.structs[index].name == "Library";
        for element in 0..bytes.len() / size {
            let item = &bytes[element * size..(element + 1) * size];
            for &at in offsets.iter() {
                if let Some(string) = item.get(at..)
                    && is_network_path(string)
                {
                    paths.network = true;
                }
            }
            if is_library
                && paths.libraries.len() < 4 * MAX_FILES
                && let Some(field) = file.dna.structs[index].field("filepath")
                && let Some(string) = item.get(field.offset..field.offset + field.size)
            {
                let t = text(string);
                if !t.is_empty() {
                    paths.libraries.push(t.to_vec());
                }
            }
        }
        if paths.network {
            break;
        }
    }
    paths
}

/// True when the bytes of a file name a network path (libraries it links are not followed: see
/// [`links_network_path`]). A file that cannot be read to look is not vouched for.
pub(crate) fn names_network_paths(bytes: &[u8]) -> bool {
    let Ok(data) = file::unpack(bytes) else {
        return true;
    };
    match File::parse(&data) {
        Ok(file) => scan(&file).network,
        Err(_) => true,
    }
}

/// Like [`names_network_paths`], and the libraries the file links are looked at too, beside the file
/// at `path`, and theirs in turn: at most 64 files and a total size. A library that cannot be read
/// is fine (Blender cannot read it either); one past the limits is not.
pub(crate) fn links_network_path(path: &Path, bytes: &[u8]) -> bool {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    seen.insert(canonical(path));
    let mut spent = Spent { files: 1, bytes: 0 };
    let mut queue: Vec<PathBuf> = Vec::new();
    if looks_unsafe(path, bytes, true, &mut spent, &mut seen, &mut queue) {
        return true;
    }
    while let Some(next) = queue.pop() {
        let Ok(meta) = std::fs::metadata(&next) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        spent.files += 1;
        if spent.files > MAX_FILES || meta.len() > (MAX_BYTES - spent.bytes) as u64 {
            return true;
        }
        let Ok(bytes) = std::fs::read(&next) else {
            continue;
        };
        if looks_unsafe(&next, &bytes, false, &mut spent, &mut seen, &mut queue) {
            return true;
        }
    }
    false
}

struct Spent {
    files: usize,
    bytes: usize,
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// One file of the walk: true when it names a network path or the walk went past its limits;
/// the libraries it links not seen yet go to `queue`.
fn looks_unsafe(
    path: &Path,
    bytes: &[u8],
    first: bool,
    spent: &mut Spent,
    seen: &mut HashSet<PathBuf>,
    queue: &mut Vec<PathBuf>,
) -> bool {
    let data = match file::unpack_up_to(bytes, MAX_BYTES - spent.bytes, false) {
        Ok(data) => data,
        Err(ModelError::Malformed(m)) if m.contains("too large") => return true,
        Err(_) => return first,
    };
    spent.bytes += data.len();
    let Ok(parsed) = File::parse(&data) else {
        return first;
    };
    let found = scan(&parsed);
    if found.network {
        return true;
    }
    let dir = path.parent().unwrap_or(Path::new(""));
    for lib in found.libraries {
        let name = String::from_utf8_lossy(&lib).into_owned();
        #[cfg(not(windows))]
        let name = name.replace('\\', "/");
        let target = match name.strip_prefix("//") {
            Some(rest) => dir.join(rest),
            None if Path::new(&name).is_absolute() => PathBuf::from(&name),
            None => dir.join(&name),
        };
        if seen.insert(canonical(&target)) {
            queue.push(target);
        }
    }
    false
}
