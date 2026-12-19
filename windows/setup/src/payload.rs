//! The manifest describes a single solid XZ stream in the same file.
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use lzma_rust2::{FilterType, XzOptions, XzReader, XzWriter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::fs_ops::{Scratch, is_reparse_point};

use crate::payload_format::{MAGIC, write_payload_header};
const MAX_MANIFEST: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Manifest {
    pub version: String,
    pub files: Vec<Entry>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

impl Manifest {
    pub fn size_kib(&self) -> u32 {
        let bytes = self
            .files
            .iter()
            .fold(0u64, |sum, entry| sum.saturating_add(entry.size));
        u32::try_from(bytes.div_ceil(1024)).unwrap_or(u32::MAX)
    }

    fn validate(&self) -> io::Result<()> {
        if self.version.split('.').count() != 3
            || !self.version.split('.').all(|part| {
                part.parse::<u32>().is_ok() && part.bytes().all(|byte| byte.is_ascii_digit())
            })
        {
            return Err(invalid("expected payload version x.y.z"));
        }
        let mut files = BTreeSet::new();
        let mut directories = BTreeSet::new();
        for entry in &self.files {
            if !entry.path.split('/').all(valid_component) {
                return Err(invalid(format!("invalid payload path: {}", entry.path)));
            }
            if entry.sha256.len() != 64
                || !entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err(invalid(format!("invalid SHA-256 for {}", entry.path)));
            }
            let folded = entry.path.to_uppercase();
            if directories.contains(&folded) || !files.insert(folded.clone()) {
                return Err(invalid(format!("conflicting payload path: {}", entry.path)));
            }
            for (separator, _) in folded.match_indices('/') {
                let parent = &folded[..separator];
                if files.contains(parent) {
                    return Err(invalid(format!(
                        "conflicting payload directory: {}",
                        entry.path
                    )));
                }
                directories.insert(parent.to_owned());
            }
        }
        Ok(())
    }
}

fn valid_component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| c < ' ' || "<>:\"\\|?*".contains(c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn io_with_path(result: io::Result<()>, path: &str) -> io::Result<()> {
    result.map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))
}

fn copy_hashed(reader: impl Read, writer: impl Write) -> io::Result<(u64, String)> {
    copy_hashed_with(reader, writer, &mut |_| Ok(()))
}

/// Copies and hashes, calling `on_chunk` with the size of every chunk just written.
fn copy_hashed_with(
    mut reader: impl Read,
    mut writer: impl Write,
    on_chunk: &mut dyn FnMut(u64) -> io::Result<()>,
) -> io::Result<(u64, String)> {
    let mut sha = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    let mut size = 0;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok((
                size,
                lanterna_kit::platform::hex::encode_hex(&sha.finalize()),
            ));
        }
        let bytes = &buffer[..count];
        writer.write_all(bytes)?;
        sha.update(bytes);
        size += count as u64;
        on_chunk(count as u64)?;
    }
}

fn verify(entry: &Entry, size: u64, hash: &str) -> io::Result<()> {
    if size != entry.size || !hash.eq_ignore_ascii_case(&entry.sha256) {
        return Err(invalid(format!(
            "size or SHA-256 mismatch for {}",
            entry.path
        )));
    }
    Ok(())
}

fn collect(root: &Path, relative: &str, paths: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| invalid("non-Unicode payload path"))?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if !valid_component(&name) || is_reparse_point(&metadata) {
            return Err(invalid(format!(
                "unsupported payload path: {}",
                entry.path().display()
            )));
        }
        let path = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if metadata.is_dir() {
            collect(root, &path, paths)?;
        } else if metadata.is_file() {
            paths.push(path);
        }
    }
    Ok(())
}

/// Packages every regular file under the source, ordered by its manifest path.
pub fn pack(root: &Path, output: &Path, version: &str) -> io::Result<Manifest> {
    let root = root.canonicalize()?;
    let output = std::path::absolute(output)?;
    let parent = output
        .parent()
        .ok_or_else(|| invalid("output requires a parent directory"))?;
    let parent = parent.canonicalize()?;
    if parent
        .ancestors()
        .any(|dir| dir.as_os_str().eq_ignore_ascii_case(root.as_os_str()))
    {
        return Err(invalid(
            "payload output must be outside its source directory",
        ));
    }
    let mut paths = Vec::new();
    collect(&root, "", &mut paths)?;
    paths.sort_unstable();
    let files = paths
        .into_iter()
        .map(|path| {
            let (size, sha256) = copy_hashed(File::open(root.join(&path))?, io::sink())?;
            Ok(Entry { path, size, sha256 })
        })
        .collect::<io::Result<_>>()?;
    let manifest = Manifest {
        version: version.into(),
        files,
    };
    manifest.validate()?;
    let json = serde_json::to_vec(&manifest).map_err(invalid_json)?;
    if json.len() > MAX_MANIFEST {
        return Err(invalid("payload manifest is too large"));
    }

    let scratch = Scratch::new(&parent, "Lanterna.pack-")?;
    let temporary = scratch.path().join("payload");
    let mut out = BufWriter::new(File::create(&temporary)?);
    write_payload_header(&mut out, &json)?;

    let mut options = XzOptions::with_preset(9);
    // Match XZ's extreme preset and normalize x86 CALL/JMP offsets before LZMA2.
    options.lzma_options.nice_len = 273;
    options.lzma_options.depth_limit = 512;
    options.prepend_pre_filter(FilterType::BcjX86, 0);
    let mut encoder = XzWriter::new(out, options)?;
    for entry in &manifest.files {
        let (size, hash) = copy_hashed(File::open(root.join(&entry.path))?, &mut encoder)?;
        verify(entry, size, &hash)?;
    }
    let mut out = encoder.finish()?;
    out.flush()?;
    out.get_ref().sync_all()?;
    drop(out);
    fs::rename(temporary, output)?;
    Ok(manifest)
}

fn invalid_json(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn read_manifest(reader: &mut impl Read) -> io::Result<Manifest> {
    let mut magic = [0; 8];
    reader.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid("invalid payload magic"));
    }
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let size = u32::from_le_bytes(length) as usize;
    if size > MAX_MANIFEST {
        return Err(invalid("payload manifest is too large"));
    }
    let mut json = vec![0; size];
    reader.read_exact(&mut json)?;
    let manifest: Manifest = serde_json::from_slice(&json).map_err(invalid_json)?;
    manifest.validate()?;
    Ok(manifest)
}

/// Reads the version from the uncompressed payload header.
pub(crate) fn version(mut payload: &[u8]) -> io::Result<String> {
    Ok(read_manifest(&mut payload)?.version)
}

/// Extracts and checks every entry in an existing, empty staging directory.
pub fn extract(reader: impl Read, dest: &Path) -> io::Result<Manifest> {
    extract_with(reader, dest, &mut |_, _| Ok(()))
}

/// Like `extract`, calling `on_chunk(done, total)` in bytes after every chunk of file contents.
/// An error from the callback stops the extraction and is returned.
pub fn extract_with(
    mut reader: impl Read,
    dest: &Path,
    on_chunk: &mut dyn FnMut(u64, u64) -> io::Result<()>,
) -> io::Result<Manifest> {
    if is_reparse_point(&fs::symlink_metadata(dest)?) || fs::read_dir(dest)?.next().is_some() {
        return Err(invalid(
            "payload destination must be an empty staging directory",
        ));
    }
    let manifest = read_manifest(&mut reader)?;
    let total = manifest
        .files
        .iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.size));
    let mut done = 0u64;
    let mut decoder = XzReader::new_mem_limit(BufReader::new(reader), false, 128 * 1024);
    on_chunk(0, total)?;
    for entry in &manifest.files {
        let mut chunk = |count: u64| {
            done += count;
            on_chunk(done, total)
        };
        io_with_path(
            extract_file(&mut decoder, dest, entry, &mut chunk),
            &entry.path,
        )?;
    }
    if decoder.read(&mut [0])? != 0 || decoder.into_inner().read(&mut [0])? != 0 {
        return Err(invalid("trailing data after payload contents"));
    }
    Ok(manifest)
}

fn extract_file(
    reader: &mut impl Read,
    dest: &Path,
    entry: &Entry,
    on_chunk: &mut dyn FnMut(u64) -> io::Result<()>,
) -> io::Result<()> {
    let path: PathBuf = dest.join(&entry.path);
    fs::create_dir_all(path.parent().unwrap())?;
    let output = File::create_new(path)?;
    let (size, hash) = copy_hashed_with(reader.take(entry.size), output, on_chunk)?;
    verify(entry, size, &hash)
}
