//! Playlists from a folder's media files or an explicit selection.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::media::formats::{MediaKind, is_media_file, kind_of_path};
pub use crate::media::formats::{VIDEO_EXTENSIONS, is_video_file};
use crate::video360::insta360::{lrv_original_of, primary_of};

/// Case-insensitive natural order: digit runs compare by value (`ep2` < `ep10`).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().flat_map(char::to_lowercase).peekable();
    let mut bi = b.chars().flat_map(char::to_lowercase).peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na = take_digits(&mut ai);
                let nb = take_digits(&mut bi);
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn take_digits<I: Iterator<Item = char>>(it: &mut std::iter::Peekable<I>) -> String {
    let mut s = String::new();
    while let Some(c) = it.peek().copied() {
        if c.is_ascii_digit() {
            s.push(c);
            it.next();
        } else {
            break;
        }
    }
    s
}

/// An Insta360 file that folder playlists leave out because another entry stands for it: the `_10_`
/// file of a pair (its `_00_` file exists) or an LRV preview (its `VID_..._00_` recording exists).
fn is_hidden_insta360(path: &Path) -> bool {
    primary_of(path) != path
        || lrv_original_of(path).is_some_and(|original| exists_ignoring_case(&original))
}

/// `path` is a file, or a file of the same folder has its name in other letter case: the recording
/// an LRV points to is named `….insv`, which on a case-sensitive file system misses a `….INSV` one.
fn exists_ignoring_case(path: &Path) -> bool {
    if path.is_file() {
        return true;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Same cap as the LRV lookup: a folder of recordings has a few hundred files.
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.take(100_000).filter_map(Result::ok).any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                && e.path().is_file()
        })
    })
}

/// How playback repeats. `File` is exposed for the caller to handle through mpv's `loop-file`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    File,
    Folder,
}

impl Repeat {
    /// The next mode of the repeat command: off, the file, the folder, off again.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::File,
            Self::File => Self::Folder,
            Self::Folder => Self::Off,
        }
    }
}

/// Whether a file can be stepped to from place `(index, count)` of the folder playlist. Inside a
/// folder, [`Repeat::Folder`] always allows it because the playlist wraps round; otherwise the
/// ends have no neighbour. Callers that never wrap (media-session controls) pass [`Repeat::Off`].
pub fn can_step(position: Option<(usize, usize)>, forward: bool, repeat: Repeat) -> bool {
    position
        .is_some_and(|(i, n)| repeat == Repeat::Folder || if forward { i + 1 < n } else { i > 0 })
}

/// The A-B repeat of the open file: nothing, a first point waiting for the second, or the range
/// that loops. Seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AbLoop {
    #[default]
    Off,
    Point(f64),
    Range(f64, f64),
}

impl AbLoop {
    /// What pressing the A-B key does at `position`: the first press sets A, the second sets B (in
    /// either order), the third clears. An empty range (points less than 1 ms apart) and a
    /// position that is not a time are ignored; an active range clears whatever the position.
    pub fn advance(self, position: f64) -> Self {
        if matches!(self, Self::Range(_, _)) {
            return Self::Off;
        }
        if !position.is_finite() || position < 0.0 {
            return self;
        }
        match self {
            Self::Off => Self::Point(position),
            Self::Point(a) if (position - a).abs() >= 0.001 => {
                Self::Range(a.min(position), a.max(position))
            }
            _ => self,
        }
    }

    /// The range mpv loops over, once both points are set.
    pub fn range(self) -> Option<(f64, f64)> {
        match self {
            Self::Range(a, b) => Some((a, b)),
            _ => None,
        }
    }
}

/// What an open request does with a set of files that must keep the order they came in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenSelection {
    /// One file: it plays and its folder is the playlist.
    Single(PathBuf),
    /// An explicit playlist of the files, in the order received (also the empty selection).
    Playlist(Vec<PathBuf>),
}

impl OpenSelection {
    /// One path is a [`Single`](Self::Single) file, anything else a playlist.
    pub fn from_paths(mut paths: Vec<PathBuf>) -> Self {
        if paths.len() == 1 {
            Self::Single(paths.remove(0))
        } else {
            Self::Playlist(paths)
        }
    }

    pub fn into_paths(self) -> Vec<PathBuf> {
        match self {
            Self::Single(path) => vec![path],
            Self::Playlist(paths) => paths,
        }
    }
}

/// How [`prepare_open`] filters a set of files. The default keeps everything as given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpenSelectionPolicy {
    /// Leave out files that do not exist, unless that leaves nothing: the original set is kept so
    /// the failure is reported for its first file.
    pub prune_missing: bool,
    /// Open only the media files (video and audio) when there are any, else the first file.
    pub media_first: bool,
    /// Directories are not files: skip them (before looking for media).
    pub skip_directories: bool,
}

/// Decides what to open from `paths`, keeping their order: first the directories and (with
/// `media_first`) the non-media files are left out, then (with `prune_missing`) the missing ones.
pub fn prepare_open(paths: Vec<PathBuf>, policy: OpenSelectionPolicy) -> OpenSelection {
    let mut paths = paths;
    if policy.skip_directories {
        paths.retain(|p| !p.is_dir());
    }
    if policy.media_first {
        let media: Vec<PathBuf> = paths.iter().filter(|p| is_media_file(p)).cloned().collect();
        paths = if media.is_empty() {
            paths.into_iter().take(1).collect()
        } else {
            media
        };
    }
    if policy.prune_missing {
        let existing: Vec<PathBuf> = paths.iter().filter(|p| p.is_file()).cloned().collect();
        if !existing.is_empty() {
            paths = existing;
        }
    }
    OpenSelection::from_paths(paths)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shuffle {
    rng: u64,
    /// Original position of each entry, including repeated paths in explicit selections.
    natural_indices: Vec<usize>,
}

impl Shuffle {
    fn random_index(&mut self, len: usize) -> usize {
        // SplitMix64 accepts any seed, including zero.
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.rng;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ (x >> 31)) % len as u64) as usize
    }

    fn swap(&mut self, items: &mut [PathBuf], a: usize, b: usize) {
        items.swap(a, b);
        self.natural_indices.swap(a, b);
    }

    fn shuffle_from(&mut self, items: &mut [PathBuf], start: usize) {
        for i in (start + 1..items.len()).rev() {
            let j = start + self.random_index(i - start + 1);
            self.swap(items, i, j);
        }
    }
}

/// The current playlist and playback order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPlaylist {
    items: Vec<PathBuf>,
    index: usize,
    repeat: Repeat,
    shuffle: Option<Shuffle>,
}

impl FolderPlaylist {
    fn new(items: Vec<PathBuf>, index: usize) -> Self {
        Self {
            items,
            index,
            repeat: Repeat::Off,
            shuffle: None,
        }
    }

    /// Builds the playlist for `path`. Unknown extensions use video siblings.
    /// An unreadable folder yields a one-item playlist.
    ///
    /// The `_10_` file of an Insta360 pair stands for its `_00_` file (see [`primary_of`]): the pair is one
    /// playlist entry, and opening either file makes the `_00_` file current. An LRV preview whose
    /// `VID_..._00_` recording is in the folder is hidden too; opening the LRV itself keeps it in the list.
    pub fn for_file(path: &Path) -> FolderPlaylist {
        let path = &primary_of(path);
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let kind = kind_of_path(path).unwrap_or(MediaKind::Video);
        let mut items: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| {
                        kind_of_path(p) == Some(kind) && p.is_file() && !is_hidden_insta360(p)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let name_of = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let target = name_of(path);
        // The exact name wins; the case-insensitive match only covers a name the file system reports
        // with another case (Windows, default macOS volumes).
        let find = |items: &[PathBuf]| {
            items.iter().position(|p| name_of(p) == target).or_else(|| {
                items
                    .iter()
                    .position(|p| name_of(p).eq_ignore_ascii_case(&target))
            })
        };
        if find(&items).is_none() {
            items.push(path.to_path_buf());
        }
        items.sort_by(|a, b| natural_cmp(&name_of(a), &name_of(b)).then_with(|| a.cmp(b)));
        let index = find(&items).unwrap_or(0);
        Self::new(items, index)
    }

    /// Makes the current entry the file that actually plays. For an Insta360 pair the entry is the
    /// `_00_` file; when only the `_10_` file can be used, that is the file that plays and the entry
    /// names it (and names the `_00_` file again once that one plays). Any other path, or one that
    /// does not belong to the current entry's pair, is ignored.
    pub fn set_current_path(&mut self, played: &Path) {
        let Some(current) = self.items.get_mut(self.index) else {
            return;
        };
        if current != played
            && crate::video360::insta360::is_insta360_name(played)
            && primary_of(played) == primary_of(current)
        {
            *current = played.to_path_buf();
        }
    }

    /// Builds a playlist in input order, keeping only supported audio and video extensions.
    /// The first supported item becomes current.
    pub fn from_files(paths: impl IntoIterator<Item = impl AsRef<Path>>) -> Self {
        let mut items: Vec<PathBuf> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for path in paths {
            let path = path.as_ref();
            if !is_media_file(path) {
                continue;
            }
            // Both files of an Insta360 pair are one entry.
            let path = primary_of(path);
            if !crate::video360::insta360::is_insta360_name(&path) || seen.insert(path.clone()) {
                items.push(path);
            }
        }
        Self::new(items, 0)
    }

    /// Builds a playlist from an already ordered selection (supported extensions only). `current`
    /// stays current when it is in the list; otherwise the first item is.
    pub fn from_selection(
        paths: impl IntoIterator<Item = impl AsRef<Path>>,
        current: Option<&Path>,
    ) -> Self {
        let mut playlist = Self::from_files(paths);
        if let Some(current) = current
            && let Some(index) = playlist.items.iter().position(|p| p == current)
        {
            playlist.index = index;
        }
        playlist
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    pub fn is_shuffled(&self) -> bool {
        self.shuffle.is_some()
    }

    /// Shuffles with the current item first, or restores the original order at the current item.
    pub fn set_shuffle(&mut self, enabled: bool) {
        if enabled {
            let seed = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos() as u64);
            self.enable_shuffle(seed);
        } else if let Some(mut shuffle) = self.shuffle.take() {
            self.index = shuffle
                .natural_indices
                .get(self.index)
                .copied()
                .unwrap_or(0);
            for i in 0..self.items.len() {
                while shuffle.natural_indices[i] != i {
                    let target = shuffle.natural_indices[i];
                    shuffle.swap(&mut self.items, i, target);
                }
            }
        }
    }

    fn enable_shuffle(&mut self, seed: u64) {
        if self.is_shuffled() {
            return;
        }
        let mut shuffle = Shuffle {
            rng: seed,
            natural_indices: (0..self.items.len()).collect(),
        };
        if !self.items.is_empty() {
            shuffle.swap(&mut self.items, 0, self.index);
            shuffle.shuffle_from(&mut self.items, 1);
            self.index = 0;
        }
        self.shuffle = Some(shuffle);
    }

    fn wrap_to(&mut self, index: usize) -> Option<&Path> {
        if self.repeat != Repeat::Folder || self.items.is_empty() {
            return None;
        }
        if let Some(shuffle) = &mut self.shuffle {
            let outgoing = shuffle.natural_indices[self.index];
            shuffle.shuffle_from(&mut self.items, 0);
            let len = self.items.len();
            if len > 1 && shuffle.natural_indices[index] == outgoing {
                let other = (index + 1 + shuffle.random_index(len - 1)) % len;
                shuffle.swap(&mut self.items, index, other);
            }
        }
        self.index = index;
        self.current()
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub(crate) fn select(&mut self, index: usize) {
        debug_assert!(index < self.items.len());
        self.index = index;
    }

    pub fn current(&self) -> Option<&Path> {
        self.items.get(self.index).map(PathBuf::as_path)
    }

    /// Moves to the next file, wrapping at the end in [`Repeat::Folder`] mode.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&Path> {
        if self.index + 1 < self.items.len() {
            self.index += 1;
            self.current()
        } else {
            self.wrap_to(0)
        }
    }

    /// Moves to the previous file, wrapping at the start in [`Repeat::Folder`] mode.
    pub fn previous(&mut self) -> Option<&Path> {
        if self.index > 0 {
            self.index -= 1;
            self.current()
        } else {
            self.wrap_to(self.items.len().saturating_sub(1))
        }
    }
}

#[cfg(test)]
mod tests;
