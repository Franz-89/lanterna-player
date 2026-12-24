//! Saving the turn of a photo in the file: the orientation a JPEG, a TIFF or a HEIC says is changed
//! and the pixels are left alone, so the turn costs nothing in quality and any viewer shows it.
//!
//! The photo belongs to the user, so every doubt ends in "not saved" with the file as it was:
//! - the file must still be the one that was read (size and modification time), be of a format
//!   whose structure parses, and not be read-only;
//! - what can be said in the bytes that are there is overwritten in place, after all of them are
//!   found as they were read, and put back when they do not read back;
//! - otherwise a copy next to the file is written, checked, and then takes the place of the
//!   original, keeping its attributes, ACL and streams.
//!
//! Each format (`jpeg`, `tiff`, `heif`) says which bytes change and how its copy is checked.
//!
//! An XMP `tiff:Orientation` is left as it is: our reader and mpv do not take it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use super::ImageFormat;
use super::sniff::sniff;

#[cfg(not(windows))]
mod attributes;
mod heif;
mod ifd;
mod jpeg;
mod tiff;

/// Largest file read into memory to be checked and copied.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// The orientations as matrices `[a, b, c, d]` (rows `a b` and `c d`) that take a point of the
/// stored picture to the one shown, with x to the right and y down.
const MATRICES: [[i8; 4]; 8] = [
    [1, 0, 0, 1],
    [-1, 0, 0, 1],
    [-1, 0, 0, -1],
    [1, 0, 0, -1],
    [0, 1, 1, 0],
    [0, -1, 1, 0],
    [0, -1, -1, 0],
    [0, 1, -1, 0],
];
/// A quarter turn clockwise.
const QUARTER_TURN: [i8; 4] = [0, -1, 1, 0];

fn multiply(l: [i8; 4], r: [i8; 4]) -> [i8; 4] {
    [
        l[0] * r[0] + l[1] * r[2],
        l[0] * r[1] + l[1] * r[3],
        l[2] * r[0] + l[3] * r[2],
        l[2] * r[1] + l[3] * r[3],
    ]
}

/// The orientation (`1..=8`) of a picture shown as `orientation` (anything else counts as 1) and
/// then turned by `quarter_turns` clockwise. Mirrored orientations stay mirrored.
pub(crate) fn compose(orientation: u8, quarter_turns: u32) -> u8 {
    let mut shown = match orientation {
        1..=8 => MATRICES[usize::from(orientation) - 1],
        _ => MATRICES[0],
    };
    for _ in 0..quarter_turns % 4 {
        shown = multiply(QUARTER_TURN, shown);
    }
    MATRICES
        .iter()
        .position(|m| *m == shown)
        .map_or(1, |i| i as u8 + 1)
}

/// What says a file is still the one that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    len: u64,
    modified: Option<SystemTime>,
}

impl FileIdentity {
    /// The identity of the file `path` leads to (a link is followed).
    pub fn of(path: &Path) -> io::Result<Self> {
        Ok(Self::from(&fs::metadata(path)?))
    }
}

impl From<&fs::Metadata> for FileIdentity {
    fn from(meta: &fs::Metadata) -> Self {
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

/// Why the orientation was not saved. The file is as it was in every case.
#[derive(Debug)]
pub(crate) enum SaveError {
    /// The file is not the one that was read: someone else changed it.
    Changed,
    /// The file or its folder cannot be written.
    ReadOnly,
    /// The file is not one that is safe to change.
    Refused(&'static str),
    Io(io::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Changed => f.write_str("the file changed since it was read"),
            Self::ReadOnly => f.write_str("the file cannot be written"),
            Self::Refused(why) => write!(f, "not changed: {why}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl SaveError {
    /// A copy that is not what was meant to be written.
    fn bad_copy(why: &'static str) -> Self {
        Self::Io(io::Error::other(why))
    }
}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        // A read-only volume or mount is as unwritable as a file without the permission.
        if matches!(
            e.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
        ) {
            Self::ReadOnly
        } else {
            Self::Io(e)
        }
    }
}

/// What a save did to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Saved {
    /// The file now.
    pub(crate) identity: FileIdentity,
    /// Where bytes were inserted, and how many: what lay at or after the first moved by the second.
    pub(crate) inserted_at: u64,
    pub(crate) inserted: u64,
    /// Nothing was written: the file said it already.
    pub(crate) unchanged: bool,
}

/// Bytes of the file that change: `old` at `at` becomes `new`, of the same length.
#[derive(Clone)]
struct Patch {
    at: u64,
    old: Vec<u8>,
    new: Vec<u8>,
}

/// What a save has to do to the file.
enum Plan {
    Nothing,
    InPlace(Vec<Patch>),
    Rewrite(Rewrite),
}

/// A copy with bytes inserted: `prefix`, then `data[tail_from..]` with the `patches`.
struct Rewrite {
    /// The file as it was read.
    data: Vec<u8>,
    prefix: Vec<u8>,
    tail_from: usize,
    /// Changes at or after `tail_from`, at positions of `data`, sorted.
    patches: Vec<Patch>,
    /// What the format asks of the finished copy, given the file as it was and the copy.
    check: Check,
}

type Check = Box<dyn Fn(&[u8], &[u8]) -> Result<(), SaveError>>;

/// Reads the orientation a file says, as its format does.
type ReadBack = fn(&mut BufReader<File>) -> u8;

/// The whole file at `path`, which has `len` bytes.
fn read_whole(path: &Path, len: u64) -> Result<Vec<u8>, SaveError> {
    if len > MAX_FILE_BYTES {
        return Err(SaveError::Refused("the file is too big"));
    }
    let data = fs::read(path)?;
    if data.len() as u64 != len {
        return Err(SaveError::Changed);
    }
    Ok(data)
}

/// Saves `new` (`1..=8`) as the orientation of the photo at `path`, which must still be the file
/// `expected` describes. A link is followed and its target written. Returns what happened to the
/// bytes, or why nothing was written (the file is then as it was).
pub(crate) fn save_orientation(
    path: &Path,
    expected: FileIdentity,
    new: u8,
) -> Result<Saved, SaveError> {
    if !(1..=8).contains(&new) {
        return Err(SaveError::Refused("no such orientation"));
    }
    let real = fs::canonicalize(path)?;
    let meta = fs::metadata(&real)?;
    if !meta.is_file() {
        return Err(SaveError::Refused("not a file"));
    }
    if FileIdentity::from(&meta) != expected {
        return Err(SaveError::Changed);
    }
    if meta.permissions().readonly() {
        return Err(SaveError::ReadOnly);
    }
    let (plan, read_back): (_, ReadBack) = match sniff(&real).map(|s| s.format) {
        Some(ImageFormat::Jpeg) => (jpeg::plan(&real, meta.len(), new), jpeg::orientation),
        Some(ImageFormat::Tiff) => (tiff::plan(&real, meta.len(), new), tiff::orientation),
        Some(ImageFormat::Heif) => (heif::plan(&real, meta.len(), new), heif::orientation),
        _ => return Err(SaveError::Refused("not a format whose turn is saved")),
    };
    let reads_back = || File::open(&real).is_ok_and(|f| read_back(&mut BufReader::new(f)) == new);
    match plan? {
        Plan::Nothing => Ok(Saved {
            identity: expected,
            inserted_at: 0,
            inserted: 0,
            unchanged: true,
        }),
        Plan::InPlace(patches) => {
            write_in_place(&real, expected, &patches, &reads_back)?;
            Ok(Saved {
                identity: FileIdentity::of(&real)?,
                inserted_at: 0,
                inserted: 0,
                unchanged: false,
            })
        }
        Plan::Rewrite(rewrite) => {
            let identity = rewrite.run(&real, expected, &reads_back)?;
            Ok(Saved {
                identity,
                inserted_at: rewrite.tail_from as u64,
                inserted: (rewrite.prefix.len() - rewrite.tail_from) as u64,
                unchanged: false,
            })
        }
    }
}

fn read_bytes(file: &mut File, at: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; len];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn write_bytes(file: &mut File, at: u64, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(at))?;
    file.write_all(bytes)
}

/// Puts the old bytes of every patch back.
fn put_back(file: &mut File, patches: &[Patch]) {
    for patch in patches {
        let _ = write_bytes(file, patch.at, &patch.old);
    }
    let _ = file.sync_data();
}

/// Overwrites the bytes of `patches`, then reads them and the orientation back; the old bytes are
/// put back when anything is not as it should be. Nothing is written unless all of them are there.
fn write_in_place(
    path: &Path,
    expected: FileIdentity,
    patches: &[Patch],
    reads_back: &dyn Fn() -> bool,
) -> Result<(), SaveError> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    if FileIdentity::from(&file.metadata()?) != expected {
        return Err(SaveError::Changed);
    }
    for patch in patches {
        if patch.old.len() != patch.new.len()
            || read_bytes(&mut file, patch.at, patch.old.len())? != patch.old
        {
            return Err(SaveError::Changed);
        }
    }
    let written = patches
        .iter()
        .try_for_each(|p| write_bytes(&mut file, p.at, &p.new))
        .and_then(|()| file.sync_data())
        .and_then(|()| {
            for patch in patches {
                if read_bytes(&mut file, patch.at, patch.new.len())? != patch.new {
                    return Err(io::Error::other("the bytes written do not read back"));
                }
            }
            Ok(())
        });
    if let Err(e) = written {
        put_back(&mut file, patches);
        return Err(e.into());
    }
    drop(file);
    if !reads_back() {
        if let Ok(mut file) = OpenOptions::new().write(true).open(path) {
            put_back(&mut file, patches);
        }
        return Err(SaveError::Io(io::Error::other(
            "the orientation does not read back",
        )));
    }
    Ok(())
}

impl Rewrite {
    /// Makes the checked copy and puts it in the place of the file.
    fn run(
        &self,
        real: &Path,
        expected: FileIdentity,
        reads_back: &dyn Fn() -> bool,
    ) -> Result<FileIdentity, SaveError> {
        let temporary = temporary_path(real, "rotating");
        let made = self
            .write_checked(&temporary)
            .and_then(|()| install(real, &temporary, expected));
        if let Err(e) = made {
            let _ = fs::remove_file(&temporary);
            return Err(e);
        }
        let identity = FileIdentity::of(real)?;
        let len = self.prefix.len() + self.data.len() - self.tail_from;
        if identity.len != len as u64 || !reads_back() {
            return Err(SaveError::Io(io::Error::other(
                "the file replaced does not read back",
            )));
        }
        Ok(identity)
    }

    /// The part of the file after the inserted bytes, in pieces: the original's and the patched.
    fn tail_pieces(&self) -> Vec<&[u8]> {
        let mut pieces = Vec::new();
        let mut from = self.tail_from;
        for patch in &self.patches {
            let at = patch.at as usize;
            pieces.push(&self.data[from..at]);
            pieces.push(&patch.new[..]);
            from = at + patch.new.len();
        }
        pieces.push(&self.data[from..]);
        pieces
    }

    fn write_checked(&self, temporary: &Path) -> Result<(), SaveError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(temporary)?;
        file.write_all(&self.prefix)?;
        for piece in self.tail_pieces() {
            file.write_all(piece)?;
        }
        file.sync_all()?;
        drop(file);
        self.check(&fs::read(temporary)?)
    }

    /// The copy is the original with the planned bytes and nothing else, and is what its format asks.
    fn check(&self, written: &[u8]) -> Result<(), SaveError> {
        let prefix_len = self.prefix.len();
        if written.len() != prefix_len + self.data.len() - self.tail_from {
            return Err(SaveError::bad_copy("the copy has another length"));
        }
        let tail: Vec<u8> = self.tail_pieces().concat();
        if written[..prefix_len] != *self.prefix || written[prefix_len..] != tail[..] {
            return Err(SaveError::bad_copy("the copy is not what was written"));
        }
        (self.check)(&self.data, written)
    }
}

/// Puts the finished, checked copy `temporary` in the place of the file `real`, which must still
/// be the one `expected` describes (the last look before it is replaced). The copy takes over the
/// attributes of the file.
pub(crate) fn install(
    real: &Path,
    temporary: &Path,
    expected: FileIdentity,
) -> Result<(), SaveError> {
    #[cfg(not(windows))]
    attributes::carry_over(real, temporary)?;
    if FileIdentity::of(real)? != expected {
        return Err(SaveError::Changed);
    }
    replace(real, temporary)
}

/// A name for the copy, in the folder of the file: hidden, and no picture's. `purpose` is the part
/// of the name that says what the copy is for.
pub(crate) fn temporary_path(real: &Path, purpose: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    real.with_file_name(format!(
        ".{name}.{}-{unique}.{purpose}.tmp",
        std::process::id()
    ))
}

/// Puts `temporary` in the place of `original`, which keeps its attributes, ACL and streams.
#[cfg(windows)]
#[allow(unsafe_code)]
fn replace(original: &Path, temporary: &Path) -> Result<(), SaveError> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{REPLACEFILE_WRITE_THROUGH, ReplaceFileW};
    use windows::core::PCWSTR;

    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    let (original_w, temporary_w) = (wide(original), wide(temporary));
    // SAFETY: both are NUL-terminated and outlive the call; the backup name is null (none).
    let replaced = unsafe {
        ReplaceFileW(
            PCWSTR(original_w.as_ptr()),
            PCWSTR(temporary_w.as_ptr()),
            PCWSTR::null(),
            REPLACEFILE_WRITE_THROUGH,
            None,
            None,
        )
    };
    let Err(e) = replaced else {
        return Ok(());
    };
    // Without a backup name the system may fail after it removed the original, leaving the
    // finished copy under its own name: the copy is complete and checked, so it is put there.
    if !original.exists() && temporary.exists() && fs::rename(temporary, original).is_ok() {
        return Ok(());
    }
    let code = (e.code().0 as u32 & 0xFFFF) as i32;
    Err(io::Error::from_raw_os_error(code).into())
}

#[cfg(not(windows))]
fn replace(original: &Path, temporary: &Path) -> Result<(), SaveError> {
    // The attributes, owner, ACL and extended attributes were carried over by `attributes`; the mode
    // is the last word.
    fs::set_permissions(temporary, fs::metadata(original)?.permissions())?;
    fs::rename(temporary, original)?;
    Ok(())
}

#[cfg(test)]
mod tests;
