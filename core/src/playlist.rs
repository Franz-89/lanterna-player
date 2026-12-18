//! Playlists from a folder's media files or an explicit selection.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::formats::{MediaKind, is_media_file, kind_of_path};
use crate::insta360::{lrv_original_of, primary_of};
pub use crate::formats::{is_video_file, VIDEO_EXTENSIONS};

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
    primary_of(path) != path || lrv_original_of(path).is_some_and(|original| exists_ignoring_case(&original))
}

/// `path` is a file, or a file of the same folder has its name in other letter case: the recording
/// an LRV points to is named `….insv`, which on a case-sensitive file system misses a `….INSV` one.
fn exists_ignoring_case(path: &Path) -> bool {
    if path.is_file() {
        return true;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // Same cap as the LRV lookup: a folder of recordings has a few hundred files.
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .take(100_000)
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(name)) && e.path().is_file())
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
        Self { items, index, repeat: Repeat::Off, shuffle: None }
    }

    /// Builds the playlist for `path`. Unknown extensions use video siblings.
    /// An unreadable folder yields a one-item playlist.
    ///
    /// The `_10_` file of an Insta360 pair stands for its `_00_` file (see [`primary_of`]): the pair is one
    /// playlist entry, and opening either file makes the `_00_` file current. An LRV preview whose
    /// `VID_..._00_` recording is in the folder is hidden too; opening the LRV itself keeps it in the list.
    pub fn for_file(path: &Path) -> FolderPlaylist {
        let path = &primary_of(path);
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let kind = kind_of_path(path).unwrap_or(MediaKind::Video);
        let mut items: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| kind_of_path(p) == Some(kind) && p.is_file() && !is_hidden_insta360(p))
                    .collect()
            })
            .unwrap_or_default();
        let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let target = name_of(path);
        let known = items.iter().any(|p| name_of(p).eq_ignore_ascii_case(&target));
        if !known {
            items.push(path.to_path_buf());
        }
        items.sort_by(|a, b| natural_cmp(&name_of(a), &name_of(b)).then_with(|| a.cmp(b)));
        let index = items
            .iter()
            .position(|p| name_of(p).eq_ignore_ascii_case(&target))
            .unwrap_or(0);
        Self::new(items, index)
    }

    /// Makes the current entry the file that actually plays. For an Insta360 pair the entry is the
    /// `_00_` file; when only the `_10_` file can be used, that is the file that plays and the entry
    /// names it (and names the `_00_` file again once that one plays). Any other path, or one that
    /// does not belong to the current entry's pair, is ignored.
    pub fn set_current_path(&mut self, played: &Path) {
        let Some(current) = self.items.get_mut(self.index) else { return };
        if current != played && crate::insta360::is_insta360_name(played) && primary_of(played) == primary_of(current) {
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
            if !crate::insta360::is_insta360_name(&path) || seen.insert(path.clone()) {
                items.push(path);
            }
        }
        Self::new(items, 0)
    }

    /// Builds a playlist from an already ordered selection (supported extensions only). `current`
    /// stays current when it is in the list; otherwise the first item is.
    pub fn from_selection(paths: impl IntoIterator<Item = impl AsRef<Path>>, current: Option<&Path>) -> Self {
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
            let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos() as u64);
            self.enable_shuffle(seed);
        } else if let Some(mut shuffle) = self.shuffle.take() {
            self.index = shuffle.natural_indices.get(self.index).copied().unwrap_or(0);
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
        let mut shuffle = Shuffle { rng: seed, natural_indices: (0..self.items.len()).collect() };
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
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, b"x").unwrap();
        p
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("ep2.mkv", "ep10.mkv"), Ordering::Less);
        assert_eq!(natural_cmp("EP2", "ep2"), Ordering::Equal);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Equal);
        assert_eq!(natural_cmp("a", "ab"), Ordering::Less);
        assert_eq!(natural_cmp("file99999999999999999999", "file100000000000000000000"), Ordering::Less);
    }

    #[test]
    fn the_two_files_of_an_insta360_pair_are_one_playlist_entry() {
        let dir = tempfile::tempdir().unwrap();
        let [a0, a1, b0, b1, lone] = ["VID_1_00_001.insv", "VID_1_10_001.insv", "VID_2_00_002.insv", "VID_2_10_002.insv", "VID_3_10_003.insv"]
            .map(|n| touch(dir.path(), n));
        // Opening the second file of a pair makes the first one current.
        let list = FolderPlaylist::for_file(&a1);
        assert_eq!(list.items(), [a0.clone(), b0.clone(), lone.clone()]);
        assert_eq!(list.current(), Some(a0.as_path()));
        // A selection holding both files, in any order, has one entry per pair.
        let sel = FolderPlaylist::from_files([&b1, &a1, &a0, &lone]);
        assert_eq!(sel.items(), [b0, a0, lone]);
    }

    #[test]
    fn the_current_entry_names_the_file_that_plays() {
        let dir = tempfile::tempdir().unwrap();
        let [a0, a1, b0] = ["VID_1_00_001.insv", "VID_1_10_001.insv", "VID_2_00_002.insv"].map(|n| touch(dir.path(), n));
        // The pair is played from its `_10_` file (its `_00_ file cannot be used): the entry says so.
        let mut list = FolderPlaylist::for_file(&a1);
        list.set_current_path(&a1);
        assert_eq!(list.items(), [a1.clone(), b0.clone()]);
        assert_eq!(list.current(), Some(a1.as_path()));
        // Once the `_00_` file plays again, the entry names it again.
        list.set_current_path(&a0);
        assert_eq!(list.items(), [a0.clone(), b0.clone()]);
        // The file that plays is the entry already: nothing changes. A file of another entry is ignored.
        let mut list = FolderPlaylist::for_file(&a0);
        list.set_current_path(&a0);
        list.set_current_path(&b0);
        list.set_current_path(&dir.path().join("clip.mp4"));
        assert_eq!(list.items(), [a0, b0]);
    }

    #[test]
    fn an_lrv_preview_is_hidden_next_to_its_recording_but_stays_when_opened() {
        let dir = tempfile::tempdir().unwrap();
        let [v0, _v1, lrv, other] = ["VID_20250101_100000_00_001.insv", "VID_20250101_100000_10_001.insv", "LRV_20250101_100000_11_001.insv", "zz clip.mp4"]
            .map(|n| touch(dir.path(), n));
        touch(dir.path(), "LRV_20250101_100000_11_001.lrv");
        // Pair, both previews and another video: two entries.
        let list = FolderPlaylist::for_file(&v0);
        assert_eq!(list.items(), [v0.clone(), other.clone()]);
        // Opening a hidden file keeps it as the current entry and navigation still works.
        let mut list = FolderPlaylist::for_file(&lrv);
        assert_eq!(list.items(), [lrv.clone(), v0.clone(), other.clone()]);
        assert_eq!(list.current(), Some(lrv.as_path()));
        assert_eq!(list.next(), Some(v0.as_path()));
        assert_eq!(list.previous(), Some(lrv.as_path()));
        // Opening the `_10_` file makes the `_00_` file current, as the player loads it.
        let list = FolderPlaylist::for_file(&dir.path().join("VID_20250101_100000_10_001.insv"));
        assert_eq!(list.current(), Some(v0.as_path()));
        assert_eq!(list.items().len(), 2);
    }

    #[test]
    fn an_lrv_preview_is_hidden_next_to_a_recording_in_upper_case() {
        let dir = tempfile::tempdir().unwrap();
        let v0 = touch(dir.path(), "VID_20250101_100000_00_001.INSV");
        touch(dir.path(), "LRV_20250101_100000_11_001.insv");
        assert_eq!(FolderPlaylist::for_file(&v0).items(), std::slice::from_ref(&v0));
    }

    #[test]
    fn an_lrv_preview_without_its_recording_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let lrv = touch(dir.path(), "LRV_20250101_100000_11_001.insv");
        let other = touch(dir.path(), "VID_20250101_100000_00_002.insv");
        let list = FolderPlaylist::for_file(&other);
        assert_eq!(list.items(), [lrv.clone(), other]);
        assert_eq!(FolderPlaylist::for_file(&lrv).current(), Some(lrv.as_path()));
    }

    #[test]
    fn lists_sorted_videos_and_navigates_without_wrap() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["Show ep10.mkv", "show ep2.MKV", "show ep1.mp4", "notes.txt", "cover.jpg"] {
            touch(dir.path(), n);
        }
        std::fs::create_dir(dir.path().join("sub.mkv")).unwrap();
        let mut pl = FolderPlaylist::for_file(&dir.path().join("show ep2.MKV"));
        let names: Vec<_> = pl.items().iter().map(|p| p.file_name().unwrap().to_str().unwrap().to_string()).collect();
        assert_eq!(names, ["show ep1.mp4", "show ep2.MKV", "Show ep10.mkv"]);
        assert_eq!(pl.index(), 1);
        assert!(pl.next().unwrap().ends_with("Show ep10.mkv"));
        assert!(pl.next().is_none());
        assert_eq!(pl.index(), 2);
        assert!(pl.previous().unwrap().ends_with("show ep2.MKV"));
        assert!(pl.previous().is_some());
        assert!(pl.previous().is_none());
        assert_eq!(pl.index(), 0);
    }

    #[test]
    fn lists_siblings_of_the_opened_files_kind() {
        let dir = tempfile::tempdir().unwrap();
        let mp3 = touch(dir.path(), "a.mp3");
        let flac = touch(dir.path(), "b.flac");
        let mkv = touch(dir.path(), "c.mkv");
        let txt = touch(dir.path(), "d.txt");

        assert_eq!(FolderPlaylist::for_file(&mp3).items(), &[mp3, flac]);
        assert_eq!(FolderPlaylist::for_file(&mkv).items(), std::slice::from_ref(&mkv));
        assert_eq!(FolderPlaylist::for_file(&txt).items(), &[mkv, txt]);
    }

    #[test]
    fn explicit_selection_keeps_input_order_and_filters_extensions() {
        let mut pl = FolderPlaylist::from_files(["notes.txt", "ep10.MKV", "song.flac", "ep2.mp4"]);
        let paths = ["ep10.MKV", "song.flac", "ep2.mp4"].map(PathBuf::from);
        assert_eq!(pl.items(), &paths);
        assert_eq!(pl.current(), Some(paths[0].as_path()));
        assert_eq!(pl.next(), Some(paths[1].as_path()));
    }

    #[test]
    fn only_folder_repeat_wraps_in_both_directions() {
        let mut pl = FolderPlaylist::from_files(["a.mkv", "b.mkv"]);
        pl.set_repeat(Repeat::File);
        assert_eq!(pl.repeat(), Repeat::File);
        assert_eq!(pl.previous(), None);
        assert_eq!(pl.next(), Some(Path::new("b.mkv")));
        assert_eq!(pl.next(), None);

        pl.set_repeat(Repeat::Folder);
        assert_eq!(pl.next(), Some(Path::new("a.mkv")));
        assert_eq!(pl.previous(), Some(Path::new("b.mkv")));
        let mut empty = FolderPlaylist::from_files(["junk.txt"]);
        empty.set_repeat(Repeat::Folder);
        empty.enable_shuffle(0);
        assert_eq!(empty.next(), None);
        assert_eq!(empty.previous(), None);
        let mut single = FolderPlaylist::from_files(["a.mkv"]);
        single.set_repeat(Repeat::Folder);
        single.enable_shuffle(0);
        assert_eq!(single.next(), Some(Path::new("a.mkv")));
        assert_eq!(single.previous(), Some(Path::new("a.mkv")));
    }

    #[test]
    fn shuffle_keeps_current_first_and_restores_order_at_current_item() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["ep1.mkv", "ep2.mkv", "ep3.mkv", "ep10.mkv", "ep12.mkv"].map(|name| touch(dir.path(), name));
        let mut pl = FolderPlaylist::for_file(&paths[2]);
        let mut again = pl.clone();
        pl.enable_shuffle(0);
        again.enable_shuffle(0);
        assert_eq!(pl.items(), again.items());
        assert_eq!(pl.index(), 0);
        assert_eq!(pl.current(), Some(paths[2].as_path()));
        let mut lap = pl.items().to_vec();
        lap.sort();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(lap, sorted);

        pl.set_shuffle(true);
        assert_eq!(pl.items(), again.items(), "enabling shuffle twice is a no-op");
        let current = pl.next().unwrap().to_path_buf();
        pl.set_shuffle(false);
        assert_eq!(pl.current(), Some(current.as_path()));
        assert_eq!(pl.items(), &paths);
        assert_eq!(pl.index(), paths.iter().position(|p| *p == current).unwrap());
    }

    #[test]
    fn shuffled_folder_repeat_draws_a_permutation_at_each_boundary() {
        let paths = ["a.mkv", "b.mkv", "c.mkv", "d.mkv", "e.mkv"].map(PathBuf::from);
        let mut pl = FolderPlaylist::from_files(&paths);
        pl.set_repeat(Repeat::Folder);
        pl.enable_shuffle(42);
        let first = pl.items().to_vec();
        for _ in 1..paths.len() {
            pl.next().unwrap();
        }
        let last = pl.current().unwrap().to_path_buf();
        assert_ne!(pl.next(), Some(last.as_path()));
        assert_eq!(pl.index(), 0);
        assert_ne!(pl.items(), first);
        let second = pl.items().to_vec();
        let mut sorted = second.clone();
        sorted.sort();
        assert_eq!(sorted, paths);
        assert_ne!(pl.previous(), Some(second[0].as_path()));
        assert_eq!(pl.index(), paths.len() - 1);
        let mut sorted = pl.items().to_vec();
        sorted.sort();
        assert_eq!(sorted, paths);
    }

    #[test]
    fn missing_folder_or_odd_extension_gives_single_item() {
        let pl = FolderPlaylist::for_file(Path::new("Z:/definitely/not/here/a.mkv"));
        assert_eq!(pl.items().len(), 1);
        let dir = tempfile::tempdir().unwrap();
        let odd = touch(dir.path(), "movie.xyz");
        touch(dir.path(), "a.mkv");
        let pl = FolderPlaylist::for_file(&odd);
        assert_eq!(pl.items().len(), 2);
        assert!(pl.current().unwrap().ends_with("movie.xyz"));
    }
}
