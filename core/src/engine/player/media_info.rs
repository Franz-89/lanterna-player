//! Reading the track list, chapters and media info from mpv's property nodes.

use super::*;

/// With both lenses merged the audio is the first file's; the other file's audio (an external
/// track) is not offered. A picture has no external video or audio track of its own: those
/// are the renderings added by the player to show the same picture sharper, and the clip of a
/// motion photo.
pub(super) fn visible_tracks(mut tracks: Vec<Track>, insta: InstaFile, image: bool) -> Vec<Track> {
    if insta.merged {
        tracks.retain(|t| !(t.external && t.kind == TrackKind::Audio));
    }
    if image {
        tracks.retain(|t| !(t.external && matches!(t.kind, TrackKind::Video | TrackKind::Audio)));
    }
    tracks
}

/// `aid`/`sid` arrive as `"no"`, `"auto"` or a number string.
pub(super) fn track_id(v: &MpvNode) -> Option<i64> {
    match v {
        MpvNode::String(s) => s.parse().ok(),
        MpvNode::Int(i) => Some(*i),
        _ => None,
    }
}

pub(super) struct InfoHints<'a> {
    pub(super) joined: bool,
    pub(super) sniffed: Option<&'a crate::image::Sniffed>,
    pub(super) converted: bool,
    /// The picture has a clip (set from the detection of the file).
    pub(super) motion: bool,
    /// The picture has a gain map (set from the detection of the file).
    pub(super) hdr: bool,
    pub(super) selected_vid: Option<i64>,
}

pub(super) fn read_media_info(
    mpv: &Mpv,
    path: String,
    tracks: Vec<Track>,
    list: &MpvNode,
    projection: Projection,
    hints: InfoHints<'_>,
) -> MediaInfo {
    let InfoHints {
        joined,
        sniffed,
        converted,
        motion,
        hdr,
        selected_vid,
    } = hints;
    let chapters = mpv
        .get_property_node("chapter-list")
        .map(|n| parse_chapters(&n))
        .unwrap_or_default();
    let metadata = mpv.get_property_node("metadata").unwrap_or(MpvNode::None);
    let tags: Vec<_> = match &metadata {
        MpvNode::Map(pairs) => pairs
            .iter()
            .filter_map(|(key, value)| Some((key.as_str(), value.as_str()?)))
            .collect(),
        _ => Vec::new(),
    };
    let (artist, album) = artist_and_album(&tags);
    let (w, h) = video_size_for_track(list, selected_vid);
    let title = if converted {
        std::path::Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    } else if joined {
        // Without a title tag, mpv falls back to the EDL text as its filename.
        find_tag(&tags, "title")
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
    } else {
        mpv.get_property_string("media-title").ok().and_then(|t| {
            crate::media::address::stream_title(std::path::Path::new(&path), &t).map(str::to_owned)
        })
    };
    let kind = media_kind_from_tracks(&tracks, sniffed);
    let (duration, video_rotation, image) = if kind == MediaKind::Image {
        let duration = sniffed
            .filter(|s| crate::image::playback::has_timeline(s))
            .and_then(|s| s.duration)
            .unwrap_or(0.0);
        let exif = sniffed.map_or(0, |s| crate::image::orientation::rotation(s.orientation));
        let video_rotation = if exif != 0 {
            exif
        } else {
            rotation_from_tracks(list)
        };
        let details = match sniffed {
            Some(s) => ImageDetails {
                format: Some(s.format),
                animated: s.animated,
                frame_count: s.frame_count,
                loop_count: s.loop_count,
                converted,
                motion,
                hdr,
            },
            None => ImageDetails {
                format: None,
                animated: false,
                frame_count: None,
                loop_count: None,
                converted: false,
                motion: false,
                hdr: false,
            },
        };
        (duration, video_rotation, Some(details))
    } else {
        (
            mpv.get_property_f64("duration").unwrap_or(0.0).max(0.0),
            rotation_from_tracks(list),
            None,
        )
    };
    MediaInfo {
        path,
        duration,
        title,
        kind,
        artist: artist.map(str::to_owned),
        album: album.map(str::to_owned),
        video_width: w,
        video_height: h,
        video_rotation,
        tracks,
        chapters,
        resume_position: None,
        projection,
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        image,
        model: None,
        loaded_at: Instant::now(),
    }
}

/// What the listener is told when a 3D model opens: no duration, size or tracks, only the model's facts.
pub(super) fn model_media_info(path: String, details: ModelDetails) -> MediaInfo {
    MediaInfo {
        path,
        duration: 0.0,
        title: None,
        kind: MediaKind::Model,
        artist: None,
        album: None,
        video_width: 0,
        video_height: 0,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: None,
        projection: Projection::flat(),
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        image: None,
        model: Some(details),
        loaded_at: Instant::now(),
    }
}

pub(crate) fn media_kind_from_tracks(
    tracks: &[Track],
    sniffed: Option<&crate::image::Sniffed>,
) -> MediaKind {
    if sniffed.is_some() && tracks.iter().any(|t| t.kind == TrackKind::Video) {
        return MediaKind::Image;
    }
    let has_video = tracks
        .iter()
        .any(|t| t.kind == TrackKind::Video && !t.albumart);
    if !has_video {
        return MediaKind::Audio;
    }
    let has_audio = tracks.iter().any(|t| t.kind == TrackKind::Audio);
    if !has_audio
        && tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video && !t.albumart)
            .all(|t| t.image)
    {
        MediaKind::Image
    } else {
        MediaKind::Video
    }
}

pub(super) fn artist_and_album<'a>(tags: &[(&str, &'a str)]) -> (Option<&'a str>, Option<&'a str>) {
    let find = |name| find_tag(tags, name);
    let artist = find("artist")
        .or_else(|| find("album_artist"))
        .or_else(|| find("album artist"));
    (artist, find("album"))
}

fn find_tag<'a>(tags: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    tags.iter()
        .find(|(key, value)| key.eq_ignore_ascii_case(name) && !value.is_empty())
        .map(|(_, value)| *value)
}

/// Picks the non-cover video track with the largest `demux-w` (breaking ties by `demux-h`).
pub(super) fn largest_video_track(list: &MpvNode) -> Option<i64> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter(|t| {
            t.get("type").and_then(MpvNode::as_str) == Some("video")
                && t.get("albumart").and_then(MpvNode::as_bool) != Some(true)
        })
        .filter_map(|t| {
            let id = t.get("id")?.as_i64()?;
            let w = t
                .get("demux-w")
                .and_then(MpvNode::as_i64)
                .unwrap_or(0)
                .max(0);
            let h = t
                .get("demux-h")
                .and_then(MpvNode::as_i64)
                .unwrap_or(0)
                .max(0);
            Some((id, w, h))
        })
        .max_by_key(|&(_, w, h)| (w, h))
        .map(|(id, _, _)| id)
}

#[cfg(test)]
pub(super) fn video_size_from_tracks(list: &MpvNode) -> (u32, u32) {
    video_size_for_track(list, None)
}

pub(super) fn video_size_for_track(list: &MpvNode, selected_vid: Option<i64>) -> (u32, u32) {
    let size_of = |t: &MpvNode| -> Option<(u32, u32)> {
        if t.get("type").and_then(MpvNode::as_str) != Some("video")
            || t.get("albumart").and_then(MpvNode::as_bool) == Some(true)
        {
            return None;
        }
        let w = t
            .get("demux-w")
            .and_then(MpvNode::as_i64)
            .unwrap_or(0)
            .max(0) as u32;
        let h = t
            .get("demux-h")
            .and_then(MpvNode::as_i64)
            .unwrap_or(0)
            .max(0) as u32;
        if w > 0 && h > 0 {
            let par = t.get("demux-par").and_then(MpvNode::as_f64);
            Some(display_size(w, h, par))
        } else {
            None
        }
    };
    let tracks = list.as_array().unwrap_or(&[]);
    if let Some(vid) = selected_vid
        && let Some(size) = tracks
            .iter()
            .find(|t| t.get("id").and_then(MpvNode::as_i64) == Some(vid))
            .and_then(size_of)
    {
        return size;
    }
    tracks.iter().find_map(size_of).unwrap_or((0, 0))
}

/// The size the picture is shown at before rotation: the height is kept and the width is scaled by
/// the pixel aspect ratio (mpv's convention), so 720x576 with PAR 64/45 gives 1024x576.
///
/// `demux-par` of the track list is used because it is read together with `demux-w`/`demux-h`
/// from the same node, before any frame is decoded (`video-params/*` only exists after the first
/// frame). A missing, non-finite or non-positive value counts as square pixels.
pub(super) fn display_size(w: u32, h: u32, par: Option<f64>) -> (u32, u32) {
    match par {
        Some(p) if p.is_finite() && p > 0.0 && w > 0 => {
            let scaled = (f64::from(w) * p).round();
            (scaled.clamp(1.0, f64::from(u32::MAX)) as u32, h)
        }
        _ => (w, h),
    }
}

/// Clockwise rotation from the container metadata of the first real video track.
pub(super) fn rotation_from_tracks(list: &MpvNode) -> u32 {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .find(|t| {
            t.get("type").and_then(MpvNode::as_str) == Some("video")
                && t.get("albumart").and_then(MpvNode::as_bool) != Some(true)
        })
        .and_then(|t| t.get("demux-rotation").and_then(MpvNode::as_i64))
        .map_or(0, |degrees| degrees.rem_euclid(360) as u32)
}

/// The title of a track from a file added next to the video. mpv calls such a file by its name minus the
/// name of the video, so `clip.srt` beside `clip.mp4` is left with "srt": the whole file name says more.
fn added_title(title: String, file: &str) -> String {
    let file = Path::new(file);
    let only_extension = file
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(&title));
    match file.file_name() {
        Some(name) if only_extension => name.to_string_lossy().into_owned(),
        _ => title,
    }
}

/// Converts mpv's `track-list` into tracks, skipping unknown kinds and malformed entries.
pub(crate) fn parse_tracks(list: &MpvNode) -> Vec<Track> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| {
            let kind = match t.get("type")?.as_str()? {
                "video" => TrackKind::Video,
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            let text = |k: &str| {
                t.get(k)
                    .and_then(MpvNode::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let flag = |k: &str| t.get(k).and_then(MpvNode::as_bool).unwrap_or(false);
            let title = match text("external-filename") {
                Some(file) if flag("external") => text("title").map(|t| added_title(t, &file)),
                _ => text("title"),
            };
            Some(Track {
                id: t.get("id")?.as_i64()?,
                kind,
                title,
                lang: text("lang"),
                codec: text("codec"),
                default: flag("default"),
                forced: flag("forced"),
                external: flag("external"),
                albumart: flag("albumart"),
                image: flag("image"),
            })
        })
        .collect()
}

/// Converts mpv's `chapter-list`.
pub(crate) fn parse_chapters(list: &MpvNode) -> Vec<Chapter> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter_map(|c| {
            Some(Chapter {
                title: c
                    .get("title")
                    .and_then(MpvNode::as_str)
                    .unwrap_or("")
                    .to_string(),
                start: c.get("time")?.as_f64()?,
            })
        })
        .collect()
}
