//! Reading the track list, chapters and media info from mpv's property nodes.

use super::*;

/// With both lenses merged by a filter graph the audio comes from the first file; the audio of the
/// other file (an external track) is not in the graph, so it is not offered.
pub(super) fn visible_tracks(mut tracks: Vec<Track>, insta: InstaFile) -> Vec<Track> {
    if insta.merged {
        tracks.retain(|t| !(t.external && t.kind == TrackKind::Audio));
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

pub(super) fn read_media_info(
    mpv: &Mpv,
    path: String,
    tracks: Vec<Track>,
    list: &MpvNode,
    projection: Projection,
    joined: bool,
) -> MediaInfo {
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
    let (w, h) = video_size_from_tracks(list);
    let title = if joined {
        // Without a title tag, mpv falls back to the EDL text as its filename.
        find_tag(&tags, "title")
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
    } else {
        mpv.get_property_string("media-title").ok().and_then(|t| {
            crate::media::address::stream_title(std::path::Path::new(&path), &t).map(str::to_owned)
        })
    };
    MediaInfo {
        path,
        duration: mpv.get_property_f64("duration").unwrap_or(0.0).max(0.0),
        title,
        kind: media_kind_from_tracks(&tracks),
        artist: artist.map(str::to_owned),
        album: album.map(str::to_owned),
        video_width: w,
        video_height: h,
        video_rotation: rotation_from_tracks(list),
        tracks,
        chapters,
        resume_position: None,
        projection,
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        loaded_at: Instant::now(),
    }
}

pub(crate) fn media_kind_from_tracks(tracks: &[Track]) -> MediaKind {
    if tracks
        .iter()
        .any(|t| t.kind == TrackKind::Video && !t.albumart)
    {
        MediaKind::Video
    } else {
        MediaKind::Audio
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

pub(super) fn video_size_from_tracks(list: &MpvNode) -> (u32, u32) {
    for t in list.as_array().unwrap_or(&[]) {
        if t.get("type").and_then(MpvNode::as_str) == Some("video")
            && t.get("albumart").and_then(MpvNode::as_bool) != Some(true)
        {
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
                return display_size(w, h, par);
            }
        }
    }
    (0, 0)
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
            Some(Track {
                id: t.get("id")?.as_i64()?,
                kind,
                title: text("title"),
                lang: text("lang"),
                codec: text("codec"),
                default: flag("default"),
                forced: flag("forced"),
                external: flag("external"),
                albumart: flag("albumart"),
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
