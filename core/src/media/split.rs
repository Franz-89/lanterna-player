//! Split camera recordings and their mpv timelines.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::avchd;
use crate::common::binary::bmff::movie_duration;
use crate::common::util::{canonical_media_path, folder};
use crate::video360::insta360::{self, Layout, VideoTrack, open::mpv_quote};

#[derive(Debug, PartialEq, Eq, Hash)]
enum Group {
    Filename(String),
    Insta360(u32, String),
}

/// Where a file sits in its group: the file number orders the parts, and each next part must raise
/// `index` by one of `steps`.
#[derive(Debug, Clone, Copy)]
struct Position {
    number: u32,
    index: u32,
    steps: &'static [u32],
}

fn digits(text: &str, width: usize) -> bool {
    text.len() == width && text.bytes().all(|b| b.is_ascii_digit())
}

fn named_part(name: &str) -> Option<(Group, u32)> {
    let name = name.to_ascii_uppercase();
    let (stem, ext) = name.rsplit_once('.')?;
    if matches!(ext, "MP4" | "360") {
        let camera = stem.get(..2)?;
        let number = stem.get(4..)?;
        if digits(number, 4) {
            if camera == "GO" && ext == "MP4" && stem.starts_with("GOPR") {
                return Some((Group::Filename(format!("GP{number}.{ext}")), 0));
            }
            if (matches!(camera, "GH" | "GX" | "GS") || (camera == "GP" && ext == "MP4"))
                && let Some(chapter) = stem.get(2..4).filter(|n| digits(n, 2))
                && let Ok(index @ 1..=99) = chapter.parse()
            {
                return Some((Group::Filename(format!("{camera}{number}.{ext}")), index));
            }
        }
    }

    // Both the camera's recording ID and its explicitly numbered continuation must match.
    let (base, chapter) = stem.rsplit_once('_')?;
    let mut fields = base.split('_');
    let camera = fields.next()?;
    let timestamp = fields.next()?;
    let number = fields.next()?;
    if !matches!((camera, ext), ("DJI" | "CAM", "MP4" | "OSV"))
        || !digits(timestamp, 14)
        || !digits(number, 4)
        || fields.next() != Some("D")
        || fields.next().is_some()
        || !digits(chapter, 3)
    {
        return None;
    }
    let index = chapter.parse().ok()?;
    (index != 0).then(|| (Group::Filename(format!("{base}.{ext}")), index))
}

fn is_insta_original(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("insv"))
        && !insta360::is_second_lens_file(path)
        && insta360::lrv_original_of(path).is_none()
}

/// The file number of an Insta360 name such as `VID_20231218_150323_00_022.insv`.
fn insta_number(name: &str) -> Option<u32> {
    let (stem, _) = name.rsplit_once('.')?;
    let (_, number) = stem.rsplit_once('_')?;
    digits(number, 3).then(|| number.parse().ok())?
}

/// The last component of a camera path (either separator), in lower case.
fn camera_file_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Keys an Insta360 original from its file name and trailer `file_group`.
fn insta_part(name: &str, group: &insta360::FileGroupInfo) -> Option<(Group, Position)> {
    let number = insta_number(name)?;
    // The identify field is the camera path of the first part, which names the sequence. The
    // first part may carry no identify (or name itself): it then keys on its own file name.
    let first = group
        .identify
        .as_deref()
        .map(camera_file_name)
        .filter(|n| !n.is_empty());
    let first = match first {
        Some(first) => first,
        None if group.index == 0 => name.to_ascii_lowercase(),
        None => return None,
    };
    let position = Position {
        number,
        index: group.index,
        steps: &[1, 2],
    };
    Some((Group::Insta360(group.kind, first), position))
}

fn part_key(path: &Path) -> Option<(Group, Position)> {
    let name = path.file_name()?.to_str()?;
    if is_insta_original(path) {
        let group = insta360::read_trailer(path)?.file_group?;
        return insta_part(name, &group);
    }
    let (group, index) = named_part(name)?;
    let position = Position {
        number: index,
        index,
        steps: &[1],
    };
    Some((group, position))
}

/// Splits parts sorted by number into runs of consecutive numbers whose index rises by one
/// constant step.
fn contiguous_runs<T: Copy>(parts: &[(Position, T)]) -> Vec<Vec<T>> {
    let mut runs: Vec<Vec<T>> = Vec::new();
    let mut step = None;
    let mut last: Option<Position> = None;
    for &(position, item) in parts {
        let delta = last.and_then(|prev| {
            let delta = position.index.checked_sub(prev.index)?;
            (prev.number.checked_add(1) == Some(position.number)
                && prev.steps.contains(&delta)
                && step.is_none_or(|s| s == delta))
            .then_some(delta)
        });
        match (delta, runs.last_mut()) {
            (Some(delta), Some(run)) => {
                step = Some(delta);
                run.push(item);
            }
            _ => {
                step = None;
                runs.push(vec![item]);
            }
        }
        last = Some(position);
    }
    runs
}

#[derive(Debug, PartialEq)]
struct LayoutSignature {
    paired: bool,
    tracks: Vec<VideoTrack>,
    audio: bool,
}

#[derive(Debug)]
pub(crate) struct Part {
    pub(crate) path: PathBuf,
    duration: f64,
    companion: Option<PathBuf>,
    layout: Option<LayoutSignature>,
}

impl Part {
    fn read(path: &Path) -> Option<Self> {
        let duration = movie_duration(path)?;
        let (companion, layout) = if insta360::is_insta360_name(path) {
            let info = insta360::inspect(path)?;
            let companion = match &info.layout {
                Layout::PairOfFiles { twin, .. } => {
                    let twin = twin.as_ref()?;
                    let other = insta360::inspect(twin)?;
                    if info.video_tracks.len() != 1
                        || info.video_tracks != other.video_tracks
                        || movie_duration(twin).is_none()
                    {
                        return None;
                    }
                    Some(twin.clone())
                }
                Layout::TwoTracks if !matches!(info.video_tracks.as_slice(), [a, b] if a == b) => {
                    return None;
                }
                _ => None,
            };
            if info.video_tracks.is_empty() {
                return None;
            }
            let layout = LayoutSignature {
                paired: companion.is_some(),
                tracks: info.video_tracks,
                audio: info.has_audio,
            };
            (companion, Some(layout))
        } else {
            (None, None)
        };
        Some(Self {
            path: path.to_path_buf(),
            duration,
            companion,
            layout,
        })
    }
}

#[derive(Debug)]
pub(crate) struct Recording {
    parts: Vec<Part>,
}

impl Recording {
    pub(crate) fn paths(&self) -> impl Iterator<Item = &Path> {
        self.parts.iter().map(|p| p.path.as_path())
    }

    pub(crate) fn first(&self) -> &Path {
        &self.parts[0].path
    }

    /// Matches a primary path (either lens may have been opened) and returns its timeline offset.
    pub(crate) fn start(&self, primary: &Path) -> Option<f64> {
        let recording_dir = folder(self.first());
        let part_dir = folder(primary);
        if recording_dir != part_dir
            && !canonical_media_path(recording_dir)
                .ok()
                .zip(canonical_media_path(part_dir).ok())
                .is_some_and(|(a, b)| a == b)
        {
            return None;
        }
        let mut start = 0.0;
        for part in &self.parts {
            if part
                .path
                .file_name()?
                .eq_ignore_ascii_case(primary.file_name()?)
            {
                return Some(start);
            }
            start += part.duration;
        }
        None
    }

    /// Maps a recording timestamp to the on-disk primary part and its local time.
    pub(crate) fn part_at(&self, secs: f64) -> Option<(&Path, f64)> {
        let mut start = 0.0;
        for part in &self.parts {
            let end = start + part.duration;
            if secs < end {
                return Some((&part.path, secs - start));
            }
            start = end;
        }
        None
    }

    pub(crate) fn edls(&self) -> Option<(String, Option<String>)> {
        let main = edl(self
            .parts
            .iter()
            .map(|part| (part.path.as_path(), part.duration)))?;
        // Use the main timeline's boundaries so both lenses switch at the same time.
        let companion = if self.parts[0].companion.is_some() {
            Some(edl(self.parts.iter().map(|part| {
                (
                    part.companion.as_deref().expect("paired run"),
                    part.duration,
                )
            }))?)
        } else {
            None
        };
        Some((main, companion))
    }
}

pub(crate) fn avchd_recordings(avchd: &avchd::AvchdFolder) -> Vec<Recording> {
    avchd
        .recordings
        .iter()
        .map(|parts| Recording {
            parts: parts
                .iter()
                .map(|(path, duration)| Part {
                    path: path.clone(),
                    duration: *duration,
                    companion: None,
                    layout: None,
                })
                .collect(),
        })
        .collect()
}

pub(crate) fn for_file(path: &Path) -> Option<(Recording, f64)> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mts"))
        && let Some(avchd) = avchd::resolve_stream_dir(folder(path))
    {
        return avchd_recordings(&avchd)
            .into_iter()
            .find_map(|r| r.start(path).map(|start| (r, start)));
    }
    let primary = insta360::primary_of(path);
    let key = part_key(&primary)?.0;
    let siblings: Vec<_> = std::fs::read_dir(folder(&primary))
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| p.is_file())
        .collect();
    recordings_matching(&siblings, Some(&key))
        .into_iter()
        .find_map(|r| r.start(&primary).map(|start| (r, start)))
}

pub(crate) fn recordings(paths: &[PathBuf]) -> Vec<Recording> {
    let mut out = recordings_matching(paths, None);
    if let Some(stream_dir) = paths
        .iter()
        .find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mts"))
        })
        .map(|p| folder(p))
        && let Some(avchd) = avchd::resolve_stream_dir(stream_dir)
    {
        for r in avchd_recordings(&avchd) {
            if r.parts.iter().all(|part| {
                paths.iter().any(|p| {
                    p.file_name()
                        .zip(part.path.file_name())
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                })
            }) {
                out.push(r);
            }
        }
    }
    out
}

fn recordings_matching(paths: &[PathBuf], wanted: Option<&Group>) -> Vec<Recording> {
    let mut groups = HashMap::<_, Vec<_>>::new();
    for path in paths {
        if let Some((group, position)) = part_key(path)
            && wanted.is_none_or(|key| *key == group)
        {
            groups.entry(group).or_default().push((position, path));
        }
    }

    let mut recordings = Vec::new();
    for mut parts in groups.into_values() {
        parts.sort_unstable_by_key(|(position, _)| position.number);
        // Two files claiming the same part make the group ambiguous.
        if parts.windows(2).any(|p| p[0].0.number == p[1].0.number) {
            continue;
        }
        for run in contiguous_runs(&parts).into_iter().filter(|r| r.len() > 1) {
            let mut parts = Vec::new();
            for path in run {
                let part = Part::read(path);
                if part.as_ref().is_none_or(|p| {
                    parts
                        .last()
                        .is_some_and(|last: &Part| last.layout != p.layout)
                }) {
                    take_recording(&mut parts, &mut recordings);
                }
                parts.extend(part);
            }
            take_recording(&mut parts, &mut recordings);
        }
    }
    recordings
}

fn take_recording(parts: &mut Vec<Part>, recordings: &mut Vec<Recording>) {
    let parts = std::mem::take(parts);
    if parts.len() > 1 {
        recordings.push(Recording { parts });
    }
}

fn edl(parts: impl IntoIterator<Item = (impl AsRef<Path>, f64)>) -> Option<String> {
    let mut result = String::from("edl://!no_chapters");
    for (path, duration) in parts {
        let absolute = std::path::absolute(path).ok()?;
        let filename = mpv_quote(absolute.to_str()?);
        write!(result, ";{filename},length={duration:.9}").ok()?;
    }
    Some(result)
}

#[cfg(test)]
mod tests;
