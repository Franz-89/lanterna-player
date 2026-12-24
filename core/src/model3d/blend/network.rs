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
const MAX_NEST: usize = 12;
/// Most text arrays of one structure (nested ones included) that are looked at.
const MAX_OFFSETS: usize = 1 << 16;
/// Most distinct libraries queued over a whole walk.
const MAX_QUEUED: usize = 4 * MAX_FILES;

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

/// The offsets of the text arrays of a structure, structures inside it included. False when a
/// limit cut the list short (what is beyond it was not looked at).
fn text_arrays(dna: &Dna, index: usize, base: usize, nest: usize, out: &mut Vec<usize>) -> bool {
    let Some(st) = dna.structs.get(index) else {
        return true;
    };
    for f in &st.fields {
        if f.char_array && f.size >= MIN_ARRAY {
            if out.len() >= MAX_OFFSETS {
                return false;
            }
            out.push(base + f.offset);
        } else if let Some(inner) = f.struct_index {
            let each = dna.structs[inner].size;
            if each == 0 {
                continue;
            }
            if nest >= MAX_NEST {
                return false;
            }
            for k in 0..f.size / each {
                if !text_arrays(dna, inner, base + f.offset + k * each, nest + 1, out) {
                    return false;
                }
            }
        }
    }
    true
}

/// What a file says about paths: whether one is on the network, the libraries it links by path,
/// those it holds packed, and whether a limit kept some part of it from being looked at.
pub(crate) struct Paths<'a> {
    pub network: bool,
    pub incomplete: bool,
    pub libraries: Vec<Vec<u8>>,
    pub packed: Vec<&'a [u8]>,
}

impl Paths<'_> {
    /// Not safe to hand to a program that follows paths.
    fn unsafe_to_open(&self) -> bool {
        self.network || self.incomplete
    }
}

/// Looks at every place of the file that holds a path.
pub(crate) fn scan<'a>(file: &File<'a>) -> Paths<'a> {
    let mut paths = Paths {
        network: false,
        incomplete: false,
        libraries: Vec::new(),
        packed: Vec::new(),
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
            if !text_arrays(&file.dna, index, 0, 0, &mut out) {
                // Past the limit: not safe, whatever the part that was seen says.
                out.push(usize::MAX);
            }
            out
        });
        let is_library = file.dna.structs[index].name == "Library";
        for element in 0..bytes.len() / size {
            let item = &bytes[element * size..(element + 1) * size];
            for &at in offsets.iter() {
                if at == usize::MAX {
                    paths.incomplete = true;
                } else if let Some(string) = item.get(at..)
                    && is_network_path(string)
                {
                    paths.network = true;
                }
            }
            if is_library {
                library(file, block, index, &bytes[element * size..], &mut paths);
            }
        }
        if paths.unsafe_to_open() {
            break;
        }
    }
    paths
}

/// The path of a `Library` and the file it holds packed, if any.
fn library<'a>(
    file: &File<'a>,
    block: &file::Block,
    index: usize,
    from_item: &'a [u8],
    paths: &mut Paths<'a>,
) {
    let st = &file.dna.structs[index];
    if let Some(field) = st.field("filepath")
        && let Some(string) = from_item.get(field.offset..field.offset + field.size)
    {
        let t = text(string);
        if !t.is_empty() {
            if paths.libraries.len() >= MAX_QUEUED {
                paths.incomplete = true;
            } else {
                paths.libraries.push(t.to_vec());
            }
        }
    }
    let rec = file::Rec {
        file,
        data: from_item,
        st: index,
        group: block.group,
    };
    if let Some(packed) = rec.target_of("packedfile", "PackedFile")
        && let Ok(size) = usize::try_from(packed.int("size"))
        && size > 0
    {
        match packed.bytes("data") {
            Some(data) if size <= data.len() => {
                if paths.packed.len() >= MAX_QUEUED {
                    paths.incomplete = true;
                } else {
                    paths.packed.push(&data[..size]);
                }
            }
            // A packed file that is not all there cannot be looked into.
            _ => paths.incomplete = true,
        }
    }
}

/// True when the bytes of a file name a network path, in the file or in a library it holds packed
/// (libraries it links by path are not followed: see [`links_network_path`]). A file that cannot
/// be read to look is not vouched for.
pub(crate) fn names_network_paths(bytes: &[u8]) -> bool {
    let mut walk = Walk::new();
    walk.unsafe_file(None, bytes, true)
}

/// Like [`names_network_paths`], and the libraries the file links are looked at too, beside the file
/// at `path`, and theirs in turn: at most 64 files and a total size. A library that cannot be read
/// is fine (Blender cannot read it either); one past the limits is not.
pub(crate) fn links_network_path(path: &Path, bytes: &[u8]) -> bool {
    let mut walk = Walk::new();
    walk.seen.insert(canonical(path));
    if walk.unsafe_file(Some(path), bytes, true) {
        return true;
    }
    while let Some(next) = walk.queue.pop() {
        let Ok(meta) = std::fs::metadata(&next) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        walk.files += 1;
        if walk.files > MAX_FILES || meta.len() > (MAX_BYTES - walk.bytes) as u64 {
            return true;
        }
        let Ok(bytes) = std::fs::read(&next) else {
            continue;
        };
        if walk.unsafe_file(Some(&next), &bytes, false) {
            return true;
        }
    }
    false
}

/// The state of a walk over a file and the libraries it links or holds.
struct Walk {
    files: usize,
    bytes: usize,
    seen: HashSet<PathBuf>,
    queue: Vec<PathBuf>,
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Walk {
    fn new() -> Self {
        Self {
            files: 1,
            bytes: 0,
            seen: HashSet::new(),
            queue: Vec::new(),
        }
    }

    /// One file of the walk, and the files packed in it: true when it names a network path or the
    /// walk went past its limits. The libraries it links by path, not seen yet, go to the queue
    /// (when `path` says where they are looked for).
    fn unsafe_file(&mut self, path: Option<&Path>, bytes: &[u8], first: bool) -> bool {
        let data = match file::unpack_up_to(bytes, MAX_BYTES - self.bytes, false) {
            Ok(data) => data,
            Err(ModelError::Malformed(m)) if m.contains("too large") => return true,
            Err(_) => return first,
        };
        self.bytes += data.len();
        let Ok(parsed) = File::parse(&data) else {
            return first;
        };
        let found = scan(&parsed);
        if found.unsafe_to_open() {
            return true;
        }
        if let Some(path) = path {
            let dir = path.parent().unwrap_or(Path::new(""));
            for lib in &found.libraries {
                let name = String::from_utf8_lossy(lib).into_owned();
                #[cfg(not(windows))]
                let name = name.replace('\\', "/");
                let target = match name.strip_prefix("//") {
                    Some(rest) => dir.join(rest),
                    None if Path::new(&name).is_absolute() => PathBuf::from(&name),
                    None => dir.join(&name),
                };
                if self.seen.insert(canonical(&target)) {
                    if self.seen.len() > MAX_QUEUED {
                        return true;
                    }
                    self.queue.push(target);
                }
            }
        }
        // A packed library is a file like a linked one: same limits, its own libraries beside
        // this file.
        for packed in found.packed {
            self.files += 1;
            if self.files > MAX_FILES || self.unsafe_file(path, packed, false) {
                return true;
            }
        }
        false
    }
}
