//! A reader for the ZIP container of a 3MF package: the central directory, stored and deflated
//! entries. Packages come from the internet, so every size is checked while data is produced:
//! an entry is unpacked into a buffer that grows only with the bytes the decoder really gives,
//! never with the size the archive declares, and the entries together are limited too.

use std::collections::HashMap;
use std::io::Read;

use flate2::read::DeflateDecoder;

use super::super::error::ModelError;

/// Most bytes one entry may unpack to, and all entries read from one package together.
pub(super) const ENTRY_LIMIT: u64 = 512 << 20;
pub(super) const TOTAL_LIMIT: u64 = 1 << 30;
/// Entries in the central directory that are read at all.
const MAX_ENTRIES: usize = 1 << 16;

const EOCD: [u8; 4] = [b'P', b'K', 5, 6];
const CENTRAL: [u8; 4] = [b'P', b'K', 1, 2];
const LOCAL: [u8; 4] = [b'P', b'K', 3, 4];

fn bad(message: &str) -> ModelError {
    ModelError::malformed(format!("the 3MF package is damaged: {message}"))
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    method: u16,
    compressed: u64,
    size: u64,
    local_offset: u64,
}

/// The entries of a package and what has been unpacked so far.
pub(super) struct Package<'a> {
    bytes: &'a [u8],
    entries: Vec<Entry>,
    /// Index into `entries` by `key(name)`; the first entry of a name wins.
    by_key: HashMap<String, usize>,
    taken: std::sync::atomic::AtomicU64,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The key a part name is looked up by: the OPC rules compare names without case, and a leading
/// slash or a backslash does not matter.
pub(super) fn key(name: &str) -> String {
    name.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, ModelError> {
        // The end-of-directory record is in the last 64 KiB (it ends with a comment of that size).
        let from = bytes.len().saturating_sub(22 + 0xFFFF);
        let at = bytes[from..]
            .windows(4)
            .rposition(|w| w == EOCD)
            .map(|i| from + i)
            .ok_or_else(|| bad("no central directory"))?;
        let count = u16_at(bytes, at + 10).ok_or_else(|| bad("truncated"))? as usize;
        let size = u32_at(bytes, at + 12).ok_or_else(|| bad("truncated"))? as usize;
        let offset = u32_at(bytes, at + 16).ok_or_else(|| bad("truncated"))? as usize;
        if count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
            return Err(ModelError::Unsupported("ZIP64 packages".into()));
        }
        let directory = bytes
            .get(offset..offset.saturating_add(size))
            .ok_or_else(|| bad("the central directory is outside the file"))?;
        let mut entries = Vec::with_capacity(count.min(MAX_ENTRIES).min(directory.len() / 46));
        let mut at = 0usize;
        for _ in 0..count.min(MAX_ENTRIES) {
            let head = directory
                .get(at..at + 46)
                .ok_or_else(|| bad("truncated directory"))?;
            if head[..4] != CENTRAL {
                return Err(bad("a directory record is wrong"));
            }
            let flags = u16_at(head, 8).unwrap_or(0);
            let (name_len, extra, comment) = (
                u16_at(head, 28).unwrap_or(0) as usize,
                u16_at(head, 30).unwrap_or(0) as usize,
                u16_at(head, 32).unwrap_or(0) as usize,
            );
            let raw = directory
                .get(at + 46..at + 46 + name_len)
                .ok_or_else(|| bad("truncated directory"))?;
            if flags & 1 != 0 {
                return Err(ModelError::Unsupported("encrypted 3MF packages".into()));
            }
            let (compressed, size, local_offset) = (
                u64::from(u32_at(head, 20).unwrap_or(0)),
                u64::from(u32_at(head, 24).unwrap_or(0)),
                u64::from(u32_at(head, 42).unwrap_or(0)),
            );
            if [compressed, size, local_offset].contains(&0xFFFF_FFFF) {
                return Err(ModelError::Unsupported("ZIP64 packages".into()));
            }
            entries.push(Entry {
                name: String::from_utf8_lossy(raw).into_owned(),
                method: u16_at(head, 10).unwrap_or(0),
                compressed,
                size,
                local_offset,
            });
            at += 46 + name_len + extra + comment;
        }
        let mut by_key = HashMap::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            by_key.entry(key(&e.name)).or_insert(i);
        }
        Ok(Self {
            bytes,
            entries,
            by_key,
            taken: std::sync::atomic::AtomicU64::new(0),
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    fn find(&self, name: &str) -> Option<&Entry> {
        self.by_key.get(&key(name)).map(|&i| &self.entries[i])
    }

    /// The bytes of a part, `None` when the package has no such part. `limit` caps this part.
    pub fn read(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, ModelError> {
        let Some(entry) = self.find(name) else {
            return Ok(None);
        };
        let limit = limit.min(ENTRY_LIMIT);
        if entry.size > limit {
            return Err(bad(&format!("{} is too large", entry.name)));
        }
        let local = self
            .bytes
            .get(entry.local_offset as usize..)
            .and_then(|b| b.get(..30))
            .filter(|h| h[..4] == LOCAL)
            .ok_or_else(|| bad("a local header is wrong"))?;
        let skip =
            30 + u16_at(local, 26).unwrap_or(0) as usize + u16_at(local, 28).unwrap_or(0) as usize;
        let start = (entry.local_offset as usize).saturating_add(skip);
        let data = self
            .bytes
            .get(start..start.saturating_add(entry.compressed as usize))
            .ok_or_else(|| bad("an entry is cut off"))?;
        let mut out = Vec::new();
        let read = match entry.method {
            0 => {
                out.extend_from_slice(data);
                data.len() as u64
            }
            8 => DeflateDecoder::new(data)
                .take(limit + 1)
                .read_to_end(&mut out)
                .map_err(|_| bad("an entry does not inflate"))? as u64,
            _ => return Err(ModelError::Unsupported("this ZIP compression".into())),
        };
        if read > limit || read != entry.size {
            return Err(bad(&format!("{} has the wrong size", entry.name)));
        }
        let total = self
            .taken
            .fetch_add(read, std::sync::atomic::Ordering::Relaxed)
            .saturating_add(read);
        if total > TOTAL_LIMIT {
            return Err(bad("the parts together are too large"));
        }
        Ok(Some(out))
    }
}
