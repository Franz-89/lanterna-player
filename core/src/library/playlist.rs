//! Playlists from a folder's media files or an explicit selection.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::series;
use crate::common::util::{canonical_media_path, folder};
use crate::media::avchd;
pub use crate::media::formats::{VIDEO_EXTENSIONS, is_video_file};
use crate::media::formats::{
    album_cover_filter, is_accepted_media_file, is_media_file, kind_of_path, playback_kind_of_path,
};
use crate::media::split;
use crate::video360::insta360::{file_ignoring_case, lrv_original_of, primary_of};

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

/// Orders a folder's files: by season and episode when every file is an episode of a series
/// (which natural order gets wrong when the notations differ, `1x02` next to `S01E01`), else
/// by natural name order.
fn sort_folder(items: &mut [PathBuf], name_of: impl Fn(&Path) -> String) {
    let parsed: Option<Vec<_>> = items.iter().map(|p| series::parse_path(p)).collect();
    if let Some(parsed) = parsed {
        let mut keyed: Vec<_> = parsed.into_iter().zip(items.iter().cloned()).collect();
        keyed.sort_by(|(pa, a), (pb, b)| {
            series::episode_cmp((pa, &name_of(a)), (pb, &name_of(b))).then_with(|| a.cmp(b))
        });
        for (slot, (_, path)) in items.iter_mut().zip(keyed) {
            *slot = path;
        }
    } else {
        items.sort_by(|a, b| natural_cmp(&name_of(a), &name_of(b)).then_with(|| a.cmp(b)));
    }
}

/// An Insta360 file that folder playlists leave out because another entry stands for it: the `_10_`
/// file of a pair (its `_00_` file exists) or an LRV preview (its `VID_..._00_` recording exists).
fn is_hidden_insta360(path: &Path) -> bool {
    primary_of(path) != path
        || lrv_original_of(path).is_some_and(|original| file_ignoring_case(&original).is_some())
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

/// Decides what to open from `paths`, keeping their order: first the directories (with
/// `skip_directories`) and (with `media_first`) the files without a media extension are left out,
/// then (with `prune_missing`) the missing ones. It only stats paths and never reads a file or a
/// folder's content, so a shell can call it from its UI thread; the player decides later whether a
/// folder is an AVCHD structure and whether a `.mod` is video.
/// When a selection contains audio files, images are dropped so an album's cover is not queued.
pub fn prepare_open(paths: Vec<PathBuf>, policy: OpenSelectionPolicy) -> OpenSelection {
    let mut paths = paths;
    if policy.skip_directories {
        paths.retain(|p| !p.is_dir());
    }
    if policy.media_first {
        let mut media: Vec<PathBuf> = paths
            .iter()
            .filter(|p| is_media_file(p) || p.is_dir())
            .cloned()
            .collect();
        let is_cover = album_cover_filter(&media);
        media.retain(|p| !is_cover(p));
        paths = if media.is_empty() {
            paths.into_iter().take(1).collect()
        } else {
            media
        };
    }
    if policy.prune_missing {
        let existing: Vec<PathBuf> = paths.iter().filter(|p| p.exists()).cloned().collect();
        if !existing.is_empty() {
            paths = existing;
        }
    }
    OpenSelection::from_paths(paths)
}

/// What an open request is for once network addresses and files are told apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    /// Nothing to open.
    Nothing,
    /// The one address that plays; it is not a file on disk and joins no playlist.
    Address(PathBuf),
    /// The files of the request, in the order received.
    Files(Vec<PathBuf>),
}

/// Why part of an open request was left out. The text is what the person is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OpenNotice {
    #[error("cannot open more than one address at a time")]
    SeveralAddresses,
    #[error("cannot open an address together with files")]
    AddressWithFiles,
}

/// The one rule for a request that may hold addresses and files: files win over addresses (an
/// address cannot join a playlist of files, and pruning missing files would drop it), several
/// addresses open the first, and what is left out comes back as a notice.
pub fn split_addresses(paths: Vec<PathBuf>) -> (OpenTarget, Option<OpenNotice>) {
    let (addresses, files): (Vec<_>, Vec<_>) = paths
        .into_iter()
        .partition(|path| crate::media::address::from_path(path).is_some());
    if !files.is_empty() {
        let notice = (!addresses.is_empty()).then_some(OpenNotice::AddressWithFiles);
        return (OpenTarget::Files(files), notice);
    }
    let notice = (addresses.len() > 1).then_some(OpenNotice::SeveralAddresses);
    match addresses.into_iter().next() {
        Some(first) => (OpenTarget::Address(first), notice),
        None => (OpenTarget::Nothing, None),
    }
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
    /// Made from two or more files handed over together, not from a folder.
    selection: bool,
    /// The current entry was reached by going on, or by opening the playlist: not by going back and
    /// not by picking it.
    going_on: bool,
    /// Whether an entry is the clip of the photo beside it, for the entries that were looked at.
    /// It lives with the playlist: a new folder or selection reads the files again.
    clips: HashMap<PathBuf, bool>,
}

// Directory aliases can name the same recording. The part names still belong to that directory
// even if different recordings reference the same physical file through a file symlink.
fn recording_entry_key(path: &Path) -> PathBuf {
    match (canonical_media_path(folder(path)), path.file_name()) {
        (Ok(dir), Some(name)) => dir.join(name),
        _ => path.to_path_buf(),
    }
}

impl FolderPlaylist {
    fn new(items: Vec<PathBuf>, index: usize) -> Self {
        Self {
            items,
            index,
            repeat: Repeat::Off,
            shuffle: None,
            selection: false,
            going_on: true,
            clips: HashMap::new(),
        }
    }

    /// Builds the playlist for `path`. Unknown extensions use video siblings.
    /// An unreadable folder yields a one-item playlist.
    ///
    /// The `_10_` file of an Insta360 pair stands for its `_00_` file (see [`primary_of`]): the pair is one
    /// playlist entry, and opening either file makes the `_00_` file current. An LRV preview whose
    /// `VID_..._00_` recording is in the folder is hidden too; opening the LRV itself keeps it in the list.
    pub fn for_file(path: &Path) -> FolderPlaylist {
        Self::for_open(path).0
    }

    pub(crate) fn for_avchd(dir: &Path) -> Option<Self> {
        let avchd = avchd::resolve_folder(dir)?;
        (!avchd.entries.is_empty()).then(|| Self::new(avchd.entries, 0))
    }

    pub(crate) fn for_open(path: &Path) -> (Self, Option<(split::Recording, f64)>) {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mts"))
            && let Some(avchd) = avchd::resolve_stream_dir(folder(path))
        {
            let recordings = split::avchd_recordings(&avchd);
            let opened = recordings
                .into_iter()
                .find_map(|r| r.start(path).map(|start| (r, start)));
            let target = opened.as_ref().map_or(path, |(r, _)| r.first());
            let target_name = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let items = avchd.entries;
            let index = items
                .iter()
                .position(|p| p.file_name() == target.file_name())
                .or_else(|| {
                    items.iter().position(|p| {
                        p.file_name()
                            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&target_name))
                    })
                })
                .unwrap_or(0);
            return (Self::new(items, index), opened);
        }
        let path = &primary_of(path);
        let kind = playback_kind_of_path(path);
        let mut items: Vec<PathBuf> = std::fs::read_dir(folder(path))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| {
                        kind_of_path(p).is_some_and(|c| kind.queues_with(c))
                            && p.is_file()
                            && is_accepted_media_file(p)
                            && !is_hidden_insta360(p)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let recordings = split::recordings(&items);
        let continuations: std::collections::HashSet<_> = recordings
            .iter()
            .flat_map(|recording| recording.paths().skip(1))
            .collect();
        items.retain(|p| !continuations.contains(p.as_path()));
        let opened = recordings
            .into_iter()
            .find_map(|r| r.start(path).map(|start| (r, start)));
        let path = opened.as_ref().map_or(path.as_path(), |(r, _)| r.first());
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
        sort_folder(&mut items, name_of);
        let index = find(&items).unwrap_or(0);
        (Self::new(items, index), opened)
    }

    /// Makes the current entry the file that actually plays when both paths are in the same split
    /// recording or name the lenses of the same Insta360 pair.
    pub fn set_current_path(&mut self, played: &Path) {
        let Some(current) = self.items.get_mut(self.index) else {
            return;
        };
        if current == played {
            return;
        }
        let primary = primary_of(played);
        let same_pair =
            crate::video360::insta360::is_insta360_name(played) && primary == primary_of(current);
        if same_pair
            || split::for_file(current).is_some_and(|(run, _)| run.start(&primary).is_some())
        {
            *current = played.to_path_buf();
        }
    }

    /// Builds a playlist in input order, keeping only supported media and one entry per recording.
    /// Two or more paths that give an entry make it a selection (see [`is_selection`](Self::is_selection)).
    pub fn from_files(paths: impl IntoIterator<Item = impl AsRef<Path>>) -> Self {
        Self::for_selected_open(paths).0
    }

    /// Also returns the first selected part, so an explicit open keeps its timeline offset.
    pub(crate) fn for_selected_open(
        paths: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> (Self, Option<PathBuf>) {
        let collected: Vec<PathBuf> = paths
            .into_iter()
            .map(|p| p.as_ref().to_path_buf())
            .collect();
        let is_cover = album_cover_filter(&collected);
        let mut items: Vec<PathBuf> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut first_selected = None;
        // `resolved`: the path is already one entry per recording (an AVCHD folder's clip).
        // Whether the path gave an entry of its own.
        let mut push_path = |path: &Path, resolved: bool| {
            if resolved {
                first_selected.get_or_insert_with(|| path.to_path_buf());
                let new = seen.insert(recording_entry_key(path));
                if new {
                    items.push(path.to_path_buf());
                }
                return new;
            }
            let primary = primary_of(path);
            first_selected.get_or_insert_with(|| primary.clone());
            let recording = split::for_file(&primary);
            let entry = recording
                .as_ref()
                .map_or(primary.as_path(), |(run, _)| run.first());
            let deduplicate =
                recording.is_some() || crate::video360::insta360::is_insta360_name(entry);
            let new = !deduplicate || seen.insert(recording_entry_key(entry));
            if new {
                items.push(entry.to_path_buf());
            }
            new
        };
        let mut files = 0;
        for path in &collected {
            if path.is_dir()
                && let Some(avchd) = avchd::resolve_folder(path)
            {
                // The folder was just resolved: its entries are already one per recording.
                let mut new = false;
                for entry in &avchd.entries {
                    new |= push_path(entry, true);
                }
                files += usize::from(new);
                continue;
            }
            if is_cover(path) || !is_accepted_media_file(path) {
                continue;
            }
            files += usize::from(push_path(path, false));
        }
        let playlist = Self {
            selection: files > 1,
            ..Self::new(items, 0)
        };
        (playlist, first_selected)
    }

    /// Builds a playlist from an already ordered selection (supported extensions only). `current`
    /// stays current when it is in the list; otherwise the first item is.
    pub fn from_selection(
        paths: impl IntoIterator<Item = impl AsRef<Path>>,
        current: Option<&Path>,
    ) -> Self {
        let mut playlist = Self::from_files(paths);
        if let Some(current) = current {
            let find = |path: &Path| playlist.items.iter().position(|p| p == path);
            playlist.index = find(current)
                .or_else(|| {
                    let primary = primary_of(current);
                    let recording = split::for_file(&primary);
                    let entry = recording
                        .as_ref()
                        .map_or(primary.as_path(), |(run, _)| run.first());
                    find(entry).or_else(|| {
                        let key = recording_entry_key(entry);
                        playlist
                            .items
                            .iter()
                            .position(|p| recording_entry_key(p) == key)
                    })
                })
                .unwrap_or(0);
        }
        playlist
    }

    /// Whether the files were handed over together, two or more in one go: they play one after another.
    /// The parts of one recording are one file, and so is a video with files that are not media
    /// (see [`decide_file_end`](crate::media::file_end::decide_file_end)). The playlist of a single
    /// file is its folder, which does not. It stays so wherever the user moves in the playlist.
    pub fn is_selection(&self) -> bool {
        self.selection
    }

    /// Whether the entry after the current one takes its place when the current one cannot be opened:
    /// in a selection, unless the user went back to it or picked it.
    pub(crate) fn gives_way(&self) -> bool {
        self.selection && self.going_on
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

    /// Whether `entry` was found to be the clip of a Live Photo (`Some(true)`) or not (`Some(false)`);
    /// `None` before it was looked at.
    pub fn remembered_clip(&self, entry: &Path) -> Option<bool> {
        self.clips.get(entry).copied()
    }

    /// Remembers what was found for `entry` for as long as this playlist lives.
    pub fn remember_clip(&mut self, entry: PathBuf, is_clip: bool) {
        self.clips.insert(entry, is_clip);
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub(crate) fn select(&mut self, index: usize) {
        debug_assert!(index < self.items.len());
        self.index = index;
        self.going_on = false;
    }

    pub fn current(&self) -> Option<&Path> {
        self.items.get(self.index).map(PathBuf::as_path)
    }

    /// Moves to the next file, wrapping at the end in [`Repeat::Folder`] mode.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&Path> {
        self.going_on = true;
        if self.index + 1 < self.items.len() {
            self.index += 1;
            self.current()
        } else {
            self.wrap_to(0)
        }
    }

    /// The entry [`next`](Self::next) moves to, without moving. `None` where `next` stops, and
    /// where a shuffled folder wraps: it draws a new order only when it gets there.
    pub fn peek_next(&self) -> Option<&Path> {
        let index = if self.index + 1 < self.items.len() {
            self.index + 1
        } else if self.repeat == Repeat::Folder && self.shuffle.is_none() {
            0
        } else {
            return None;
        };
        self.items.get(index).map(PathBuf::as_path)
    }

    /// Moves to the previous file, wrapping at the start in [`Repeat::Folder`] mode.
    pub fn previous(&mut self) -> Option<&Path> {
        self.going_on = false;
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
