//! Folder playlist: the media files of the same kind next to the current one, in natural order.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::formats::{MediaKind, kind_of_path};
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

/// Sorted siblings of a file with the position of the current one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPlaylist {
    items: Vec<PathBuf>,
    index: usize,
}

impl FolderPlaylist {
    /// Builds the playlist for `path`. Unknown extensions use video siblings.
    /// An unreadable folder yields a one-item playlist.
    pub fn for_file(path: &Path) -> FolderPlaylist {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let kind = kind_of_path(path).unwrap_or(MediaKind::Video);
        let mut items: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| kind_of_path(p) == Some(kind) && p.is_file())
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
        FolderPlaylist { items, index }
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn current(&self) -> Option<&Path> {
        self.items.get(self.index).map(PathBuf::as_path)
    }

    /// Moves to the next file; `None` (and no move) at the end.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&Path> {
        if self.index + 1 < self.items.len() {
            self.index += 1;
            self.current()
        } else {
            None
        }
    }

    /// Moves to the previous file; `None` (and no move) at the start.
    pub fn previous(&mut self) -> Option<&Path> {
        if self.index > 0 {
            self.index -= 1;
            self.current()
        } else {
            None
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
