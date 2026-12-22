//! File names: which files are Insta360 / DJI recordings and how the two lenses, the low-resolution copy and the original pair up.

use super::*;
use crate::common::util::folder;

/// Whether the extension is `insv`, `lrv` or `osv` (case-insensitive). `osv` is the DJI Osmo 360
/// dual-fisheye file: it has no Insta360 trailer but is played the same way as a two-track `.insv`.
pub fn is_insta360_name(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("insv")
            || e.eq_ignore_ascii_case("lrv")
            || e.eq_ignore_ascii_case("osv")
    })
}

pub(super) fn is_osv_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("osv"))
}

/// The name-based partner of a `..._00_NNN.insv` / `..._10_NNN.insv` file (`_00_` <-> `_10_`). The
/// returned path is not checked against the disk. `None` for LRV and any other name.
pub fn twin_of(path: &Path) -> Option<PathBuf> {
    let (_, flipped) = pair_parts(path)?;
    Some(path.with_file_name(flipped))
}

/// The file that stands for a pair in playlists, resume and the recent list: the `_00_` file when
/// `path` is the `_10_` file of a pair and its `_00_` partner exists on disk, else `path` itself.
pub fn primary_of(path: &Path) -> PathBuf {
    match pair_parts(path) {
        Some((false, other)) => {
            existing_file(path.with_file_name(other)).unwrap_or_else(|| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

/// Prefer the name as given before looking for a differently capitalized file.
pub(super) fn existing_file(path: PathBuf) -> Option<PathBuf> {
    if path.is_file() {
        Some(path)
    } else {
        file_ignoring_case(&path)
    }
}

/// Whether `path` is the `_10_` file of a pair, the one holding lens 2.
pub fn is_second_lens_file(path: &Path) -> bool {
    matches!(pair_parts(path), Some((false, _)))
}

/// Splits `<head>_<lens>_<digits>.<ext>` into `(head, lens, digits, ext)`; `digits` is a non-empty run of
/// ASCII digits. `None` for any other name. The callers apply their own rules to the parts.
fn recording_name_parts(path: &Path) -> Option<(&str, &str, &str, &str)> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    let (head, digits) = stem.rsplit_once('_')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (head, lens) = head.rsplit_once('_')?;
    Some((head, lens, digits, ext))
}

/// The full-quality recording an LRV preview belongs to: `LRV_<date>_<time>_11_NNN.insv` (or `.lrv`)
/// maps to `VID_<date>_<time>_00_NNN.insv` in the same folder. The returned path is not checked against
/// the disk. `None` for any other name.
pub fn lrv_original_of(path: &Path) -> Option<PathBuf> {
    let (head, lens, digits, ext) = recording_name_parts(path)?;
    if !(ext.eq_ignore_ascii_case("insv") || ext.eq_ignore_ascii_case("lrv")) {
        return None;
    }
    if lens != "11" || !head.get(..4)?.eq_ignore_ascii_case("LRV_") || head.len() == 4 {
        return None;
    }
    Some(path.with_file_name(format!("VID_{}_00_{digits}.insv", &head[4..])))
}

/// The full-resolution file to offer for an LRV preview. A split recording needs both lens
/// files. A one-file recording needs two readable, same-size lens tracks in its `_00_` file.
pub fn full_resolution_for_lrv(path: &Path) -> Option<PathBuf> {
    let original = file_ignoring_case(&lrv_original_of(path)?)?;
    if twin_of(&original).is_some_and(|twin| file_ignoring_case(&twin).is_some()) {
        return Some(original);
    }
    let info = inspect(&original)?;
    (info.layout == Layout::TwoTracks
        && matches!(info.video_tracks.as_slice(), [first, second, ..] if first == second))
    .then_some(original)
}

/// The entry of an open request (its paths in the order given) that the full-resolution question is
/// about: only the entry the request starts playing, which is the only one of a single file and else
/// the first media file, and only when its name is that of an LRV preview. The names decide; the disk is
/// not read, so an ordinary open pays nothing. A network address never qualifies.
pub fn preview_entry(paths: &[PathBuf]) -> Option<usize> {
    let single = paths.len() == 1;
    let index = paths
        .iter()
        .position(|p| single || crate::media::formats::is_media_file(p))?;
    let preview = &paths[index];
    if crate::media::address::from_path(preview).is_some() {
        return None;
    }
    lrv_original_of(preview).map(|_| index)
}

/// The entry of an open request that is an LRV preview whose complete original sits beside it
/// ([`full_resolution_for_lrv`]), with that original's path. Reads the disk: not for a UI thread.
pub fn full_resolution_offer(paths: &[PathBuf]) -> Option<(usize, PathBuf)> {
    let index = preview_entry(paths)?;
    let preview = &paths[index];
    preview.is_file().then_some(())?;
    Some((index, full_resolution_for_lrv(preview)?))
}

/// The file of `path`'s folder whose name equals its name ignoring letter case, as it is on disk (an
/// exact match wins). The recording an LRV points to is named `….insv`, which on a case-sensitive
/// file system misses a `….INSV` one, and a case-insensitive one would echo back the wrong case.
pub fn file_ignoring_case(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let mut found = None;
    // A folder of recordings has a few hundred files; the cap only guards against absurd ones.
    for entry in std::fs::read_dir(folder(path))
        .ok()?
        .take(100_000)
        .filter_map(Result::ok)
    {
        let Some(candidate) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if candidate.eq_ignore_ascii_case(name) && entry.path().is_file() {
            if candidate == name {
                return Some(entry.path());
            }
            found.get_or_insert_with(|| entry.path());
        }
    }
    found
}

/// The LRV preview that sits next to the full-quality recording `original` (`VID_<date>_<time>_00_NNN.insv`):
/// the file `LRV_<date>_<time>_11_NNN.insv` or `.lrv` of the same folder, matched with
/// [`lrv_original_of`] and ignoring letter case. `None` when there is no such file.
pub fn lrv_of(original: &Path) -> Option<PathBuf> {
    let wanted = original.file_name()?.to_str()?;
    // A folder of recordings has a few hundred files; the cap only guards against absurd ones.
    std::fs::read_dir(folder(original))
        .ok()?
        .take(100_000)
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|candidate| {
            lrv_original_of(candidate)
                .and_then(|o| {
                    o.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.eq_ignore_ascii_case(wanted))
                })
                .unwrap_or(false)
                && candidate.is_file()
        })
}

/// `(is_primary, partner file name)` for a pair file name.
pub(super) fn pair_parts(path: &Path) -> Option<(bool, String)> {
    let (head, lens, digits, ext) = recording_name_parts(path)?;
    if !ext.eq_ignore_ascii_case("insv") {
        return None;
    }
    let (primary, other) = match lens {
        "00" => (true, "10"),
        "10" => (false, "00"),
        _ => return None,
    };
    if head.is_empty() {
        return None;
    }
    Some((primary, format!("{head}_{other}_{digits}.{ext}")))
}
