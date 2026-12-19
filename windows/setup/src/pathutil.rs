//! Path helpers and the layout of the install folder.

use crate::fs_ops::{directory_exists, remove_dir};
use crate::ownership::{Owned, Placed, Retired};
use std::path::{Path, PathBuf};
use std::{fs, io};

pub(crate) fn leftovers(parent: &Path, name: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if !parent.try_exists()? {
        return Ok(found);
    }
    let prefixes = [format!("{name}.old-"), format!("{name}.failed-")];
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let file_name = entry.file_name();
        if let Some(id) = file_name.to_str().and_then(|name| {
            prefixes
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix.as_str()))
        }) && id.len() == 32
            && id.bytes().all(|c| c.is_ascii_hexdigit())
            && directory_exists(&entry.path()).unwrap_or(false)
        {
            found.push(entry.path());
        }
    }
    Ok(found)
}

pub(crate) enum Layout {
    Absent,
    /// Empty, or every entry is provably Lanterna's: the folder may be swapped as a whole.
    Whole,
    /// Holds other files too: only the known Lanterna files may be replaced or removed.
    Shared {
        known: Vec<String>,
        owned: Owned,
    },
}

pub(crate) enum Swap {
    Whole {
        old: Option<PathBuf>,
    },
    Shared {
        backup: PathBuf,
        retired: Retired,
        placed: Placed,
        old_known: Vec<String>,
    },
}

pub(crate) enum Removed {
    Nothing,
    Whole(PathBuf),
    Shared {
        backup: PathBuf,
        retired: Retired,
        known: Vec<String>,
    },
}

pub(crate) fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &text[prefix.len()..])
}

/// An absolute path without `\\?\` and `\\?\UNC\` prefixes. Device paths and other verbatim
/// forms are refused, as they would slip past the comparisons made on ordinary paths.
pub(crate) fn normalize(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let Some(text) = absolute.to_str() else {
        return Ok(absolute);
    };
    let plain = if let Some(rest) = strip_prefix_ignore_case(text, r"\\?\UNC\") {
        if rest.starts_with(r"?\") || rest.starts_with(r".\") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unsupported path: {text}"),
            ));
        }
        format!(r"\\{rest}")
    } else if let Some(rest) = strip_prefix_ignore_case(text, r"\\?\") {
        let drive = rest.as_bytes();
        if drive.len() < 3
            || !drive[0].is_ascii_alphabetic()
            || drive[1] != b':'
            || drive[2] != b'\\'
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unsupported path: {text}"),
            ));
        }
        rest.to_owned()
    } else if text.starts_with(r"\\.\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Device paths are not allowed: {text}"),
        ));
    } else {
        return Ok(absolute);
    };
    // Dots are resolved again now that the path is no longer verbatim.
    let result = std::path::absolute(plain)?;
    let left = result.to_string_lossy();
    if left.starts_with(r"\\?\") || left.starts_with(r"\\.\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Unsupported path: {text}"),
        ));
    }
    Ok(result)
}

pub(crate) fn path_key(path: &Path) -> io::Result<PathBuf> {
    Ok(PathBuf::from(
        normalize(path)?.to_string_lossy().to_uppercase(),
    ))
}

pub(crate) fn is_inside(path: &Path, root: &Path) -> io::Result<bool> {
    Ok(path_key(path)?.starts_with(path_key(root)?))
}

/// Deletes the backup only when every file in it went back; otherwise keeps it and says where.
pub(crate) fn keep_or_remove(retired: &Retired, backup: &Path) -> bool {
    if retired.restore() {
        if let Err(error) = remove_dir(backup) {
            log::warn!("Could not remove {}: {error}", backup.display());
        }
        true
    } else {
        log::error!(
            "Some Lanterna files could not be restored. Look in {}",
            backup.display()
        );
        false
    }
}

pub(crate) fn swap_error(dir: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!(
            "Could not swap {}. Close Lanterna and retry: {error}",
            dir.display()
        ),
    )
}

pub(crate) fn restore_old(dir: &Path, old: Option<&Path>) -> bool {
    if let Some(old) = old
        && let Err(error) = fs::rename(old, dir)
    {
        log::error!(
            "Could not restore {} from {}: {error}",
            dir.display(),
            old.display()
        );
        return false;
    }
    true
}
