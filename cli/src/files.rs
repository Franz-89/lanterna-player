//! The files a command works on, from what was written after it.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lanterna_core::convert::{folder_files, is_hidden};
use lanterna_core::library::playlist::natural_cmp;

/// Replaces each pattern (`*` and `?` in the name, not in the folders) with the files it names,
/// in name order, without the hidden ones. A file that has that very name wins, and a pattern
/// that names none stays as it is.
///
/// Only Windows needs it: elsewhere the shell has done it.
pub fn expand(given: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in given {
        match matching(path) {
            Some(found) if !found.is_empty() => files.extend(found),
            _ => files.push(path.clone()),
        }
    }
    files
}

/// The files `path` names as a pattern; `None` when it is none.
fn matching(path: &Path) -> Option<Vec<PathBuf>> {
    let pattern = path.file_name()?.to_str()?;
    if !pattern.contains(['*', '?']) || path.exists() {
        return None;
    }
    let folder = path.parent()?;
    let listed = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let pattern = lowercase(OsStr::new(pattern));
    let mut names: Vec<_> = fs::read_dir(listed)
        .ok()?
        .flatten()
        .filter(|entry| !is_hidden(entry))
        .map(|entry| entry.file_name())
        .filter(|name| matches(&pattern, &lowercase(name)))
        .collect();
    names.sort_by(|a, b| by_name(a, b));
    Some(names.into_iter().map(|name| folder.join(name)).collect())
}

fn lowercase(name: &OsStr) -> Vec<char> {
    name.to_string_lossy()
        .chars()
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `name` is one `pattern` stands for.
fn matches(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    // Where to start again: after the last `*`, with one more character given to it.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                p += 1;
                star = Some((p, n));
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => {
                let Some((after, taken)) = star else {
                    return false;
                };
                (p, n) = (after, taken + 1);
                star = Some((after, taken + 1));
            }
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// The order of names in the app: numbers by their value, letters in either case.
fn by_name(a: &OsStr, b: &OsStr) -> std::cmp::Ordering {
    natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b))
}

/// A file a command works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub path: PathBuf,
    /// Written by the user, not found in a folder.
    pub named: bool,
}

/// What was given and cannot be had: each path with why.
#[derive(Debug)]
pub struct Missing(pub Vec<(PathBuf, io::Error)>);

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (path, error)) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            // Windows calls a pattern that was left as it is a wrong name (error 123).
            let absent = error.kind() == io::ErrorKind::NotFound
                || (cfg!(windows) && error.raw_os_error() == Some(123));
            if absent {
                write!(f, "no such file: {}", path.display())?;
            } else {
                write!(f, "cannot read {}: {error}", path.display())?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for Missing {}

/// The paths a command is given, after [`expand`] where the shells pass a pattern as it is.
pub(crate) fn written(paths: &[PathBuf]) -> Vec<PathBuf> {
    if cfg!(windows) {
        expand(paths)
    } else {
        paths.to_vec()
    }
}

/// The files a command is given: [`list`] of what is [`written`].
pub(crate) fn given(paths: &[PathBuf]) -> Result<Vec<Listed>, Missing> {
    list(&written(paths))
}

/// Where the disk says `path` is, past links, `..` and the case of the letters: what tells that
/// two ways of writing are one file.
fn same(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// `given` without what is written a second time, however it is written; folders stay folders.
pub(crate) fn once(given: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    given
        .into_iter()
        .filter(|path| seen.insert(same(path)))
        .collect()
}

/// The files of `given`: a folder stands for the files directly in it that can be converted, in
/// name order, without the hidden ones and the clips of Live Photos. A file is listed once, however
/// it is written, and keeps the way it was written first.
pub fn list(given: &[PathBuf]) -> Result<Vec<Listed>, Missing> {
    let mut listed: Vec<Listed> = Vec::new();
    let mut at: HashMap<PathBuf, usize> = HashMap::new();
    let mut missing = Vec::new();
    let mut add = |path: PathBuf, named: bool| {
        let whole = same(&path);
        match at.get(&whole) {
            Some(&i) => listed[i].named |= named,
            None => {
                at.insert(whole, listed.len());
                listed.push(Listed { path, named });
            }
        }
    };
    for path in given {
        match fs::metadata(path) {
            Ok(found) if found.is_dir() => match folder_files(path, &[]) {
                Ok(mut files) => {
                    files.sort_by(|(a, _), (b, _)| by_name(a.as_os_str(), b.as_os_str()));
                    for (file, _) in files {
                        add(file, false);
                    }
                }
                Err(e) => missing.push((path.clone(), e)),
            },
            Ok(_) => add(path.clone(), true),
            Err(e) => missing.push((path.clone(), e)),
        }
    }
    if missing.is_empty() {
        Ok(listed)
    } else {
        Err(Missing(missing))
    }
}

#[cfg(test)]
mod tests;
