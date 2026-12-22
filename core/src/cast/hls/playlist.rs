use std::fmt::Write as _;
use std::time::Duration;

use super::super::media::{AudioCodec, CastMedia};
use super::super::plan::{AudioAction, CastPlan, OutAudio, VideoAction};
use super::super::transcode::video_bitrate;
use super::keyframes::KeyframeIndex;

/// Target segment length when copying video keyframes (~4 s, with slight slack for 23.976/29.97 fps
/// NTSC GOP multiples such as 4.004 s).
const COPY_MAX_SEGMENT: Duration = Duration::from_millis(4050);
/// Tolerance for the first keyframe in copied-video playlists: segment 0 starts at zero and must
/// begin with a keyframe at or before its first picture (within minor container rounding).
const FIRST_KEYFRAME_TOLERANCE: Duration = Duration::from_millis(10);
/// Fixed segment length when transcoding video.
const TRANSCODE_SEGMENT: Duration = Duration::from_secs(2);
/// Upper bound on generated segments so hostile declared durations cannot exhaust memory.
const MAX_SEGMENTS: usize = 1_000_000;
/// Conservative peak-to-average bitrate multiplier for copied VBR video when per-segment byte
/// sizes are not yet known.
const COPY_PEAK_FACTOR: f64 = 2.0;

/// How segment boundaries are chosen for a media playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentMode {
    /// Video copied: boundaries sit on keyframes, grouped up to ~4 s (longer gaps stay intact).
    CopyVideo,
    /// Video transcoded: fixed 2 s segments with a shorter last one.
    Transcode,
}

/// One HLS media segment in a VOD playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub index: usize,
    pub start: Duration,
    pub duration: Duration,
}

impl Segment {
    pub fn end(&self) -> Duration {
        self.start + self.duration
    }
}

/// VOD HLS media playlist schedule and text builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaPlaylist {
    mode: SegmentMode,
    duration: Duration,
    segments: Vec<Segment>,
}

impl MediaPlaylist {
    /// Builds a copied-video playlist from sorted keyframe presentation times and total `duration`.
    ///
    /// Segment 0 starts at zero and must begin with a keyframe at or before its first picture; if
    /// the first keyframe arrives later than [`FIRST_KEYFRAME_TOLERANCE`] (10 ms), or if
    /// `duration` is zero or `keyframes` is empty/over-limit, returns `None` so the caller
    /// re-encodes.
    pub fn copied(keyframes: &[Duration], duration: Duration) -> Option<MediaPlaylist> {
        if duration.is_zero()
            || keyframes.is_empty()
            || keyframes.len() > MAX_SEGMENTS
            || keyframes[0] > FIRST_KEYFRAME_TOLERANCE
        {
            return None;
        }
        let segments = group_copied_keyframes(keyframes, duration);
        (!segments.is_empty() && segments.len() <= MAX_SEGMENTS).then_some(MediaPlaylist {
            mode: SegmentMode::CopyVideo,
            duration,
            segments,
        })
    }

    /// Builds a transcoded-video playlist with fixed 2 s segments and a shorter last one.
    /// Returns `None` if `duration` is zero or exceeds [`MAX_SEGMENTS`] 2 s segments.
    pub fn transcoded(duration: Duration) -> Option<MediaPlaylist> {
        if duration.is_zero() {
            return None;
        }
        let count = duration.as_nanos().div_ceil(TRANSCODE_SEGMENT.as_nanos());
        if count == 0 || count > MAX_SEGMENTS as u128 {
            return None;
        }
        let mut segments = Vec::with_capacity(count as usize);
        let mut start = Duration::ZERO;
        while start < duration {
            let remaining = duration - start;
            let seg_dur = remaining.min(TRANSCODE_SEGMENT);
            segments.push(Segment {
                index: segments.len(),
                start,
                duration: seg_dur,
            });
            start += seg_dur;
        }
        Some(MediaPlaylist {
            mode: SegmentMode::Transcode,
            duration,
            segments,
        })
    }

    pub fn mode(&self) -> SegmentMode {
        self.mode
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Total duration of the playlist (equal to the sum of all segment durations).
    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// `EXT-X-TARGETDURATION`: ceiling of the longest segment duration in whole seconds.
    pub fn target_duration(&self) -> u64 {
        let max_dur = self
            .segments
            .iter()
            .map(|s| s.duration)
            .max()
            .unwrap_or(Duration::ZERO);
        let ceil = max_dur.as_secs() + u64::from(max_dur.subsec_nanos() > 0);
        ceil.max(1)
    }

    /// Looks up a segment by 0-based index (gives its start time and duration).
    pub fn segment(&self, index: usize) -> Option<&Segment> {
        self.segments.get(index)
    }

    /// Looks up the start time of segment `index`.
    pub fn segment_time(&self, index: usize) -> Option<Duration> {
        self.segment(index).map(|s| s.start)
    }

    /// Looks up the segment covering `time` (in `[0, duration)`), for seeks.
    pub fn segment_at(&self, time: Duration) -> Option<&Segment> {
        let idx = self.segment_index_at(time)?;
        self.segments.get(idx)
    }

    /// Looks up the 0-based segment index covering `time`, returning `None` when `time >= duration`.
    pub fn segment_index_at(&self, time: Duration) -> Option<usize> {
        if self.segments.is_empty() || time >= self.duration {
            return None;
        }
        let pos = self.segments.partition_point(|s| s.start <= time);
        Some(pos.saturating_sub(1))
    }

    /// Renders the `#EXTM3U` VOD playlist text. Passing `init_uri` emits `#EXT-X-MAP` (for fMP4).
    pub fn render(
        &self,
        init_uri: Option<&str>,
        mut segment_uri: impl FnMut(usize) -> String,
    ) -> String {
        let mut out = String::new();
        let version = if init_uri.is_some() { 6 } else { 3 };
        let _ = writeln!(out, "#EXTM3U");
        let _ = writeln!(out, "#EXT-X-VERSION:{version}");
        let _ = writeln!(out, "#EXT-X-TARGETDURATION:{}", self.target_duration());
        let _ = writeln!(out, "#EXT-X-MEDIA-SEQUENCE:0");
        let _ = writeln!(out, "#EXT-X-PLAYLIST-TYPE:VOD");
        if let Some(init) = init_uri {
            let clean = sanitize_attr(init);
            let _ = writeln!(out, "#EXT-X-MAP:URI=\"{clean}\"");
        }
        for seg in &self.segments {
            let dur_text = format_extinf_duration(seg.duration);
            let uri = sanitize_line(&segment_uri(seg.index));
            let _ = writeln!(out, "#EXTINF:{dur_text},");
            let _ = writeln!(out, "{uri}");
        }
        let _ = writeln!(out, "#EXT-X-ENDLIST");
        out
    }
}

fn group_copied_keyframes(keyframes: &[Duration], duration: Duration) -> Vec<Segment> {
    // Candidate cut points strictly inside (0, duration). Segment 0 must retain the first
    // keyframe, so we only cut at keyframes after the first one (or > 0 when first == 0).
    let mut cuts: Vec<Duration> = keyframes
        .iter()
        .copied()
        .skip(1)
        .filter(|&k| k > Duration::ZERO && k < duration)
        .collect();
    cuts.dedup();
    cuts.push(duration);

    let mut segments = Vec::new();
    let mut seg_start = Duration::ZERO;
    let mut last_fit: Option<Duration> = None;

    for boundary in cuts {
        if boundary <= seg_start {
            continue;
        }
        let span = boundary - seg_start;
        if span <= COPY_MAX_SEGMENT {
            last_fit = Some(boundary);
            continue;
        }
        if let Some(end) = last_fit.take() {
            segments.push(Segment {
                index: segments.len(),
                start: seg_start,
                duration: end - seg_start,
            });
            seg_start = end;
            if boundary - seg_start <= COPY_MAX_SEGMENT {
                last_fit = Some(boundary);
            } else {
                segments.push(Segment {
                    index: segments.len(),
                    start: seg_start,
                    duration: boundary - seg_start,
                });
                seg_start = boundary;
            }
        } else {
            // Gap between consecutive keyframes exceeds COPY_MAX_SEGMENT: keep one segment.
            segments.push(Segment {
                index: segments.len(),
                start: seg_start,
                duration: span,
            });
            seg_start = boundary;
        }
    }

    if let Some(end) = last_fit {
        segments.push(Segment {
            index: segments.len(),
            start: seg_start,
            duration: end - seg_start,
        });
    }

    segments
}

/// Formats a duration with microsecond precision when exact, or nanosecond precision otherwise,
/// so summed `#EXTINF` lines match the file duration without rounding drift.
fn format_extinf_duration(d: Duration) -> String {
    let secs = d.as_secs();
    let nanos = d.subsec_nanos();
    if nanos.is_multiple_of(1_000) {
        format!("{secs}.{:06}", nanos / 1_000)
    } else {
        format!("{secs}.{nanos:09}")
    }
}

/// A WebVTT subtitle rendition in an HLS multivariant playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleRendition {
    pub name: String,
    pub language: Option<String>,
    pub default: bool,
    pub autoselect: bool,
    pub uri: String,
}

/// A media stream variant in an HLS multivariant playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamVariant {
    pub bandwidth: u64,
    pub codecs: Option<String>,
    pub resolution: Option<(u32, u32)>,
    pub frame_rate: Option<f64>,
    pub uri: String,
}

impl StreamVariant {
    /// Derives stream metadata (bandwidth, codecs, resolution, frame rate) from `plan` and `media`.
    ///
    /// Without container codec configuration (`avcC`, `hvcC`, `esds`, Matroska `CodecPrivate`),
    /// `codecs` is omitted when profile/level cannot be known with certainty. Without per-segment
    /// byte sizes, copied-video `bandwidth` uses a conservative 2.0x peak factor over average
    /// bitrate.
    pub fn from_plan(
        plan: &CastPlan,
        media: &CastMedia,
        uri: impl Into<String>,
        file_size: u64,
    ) -> StreamVariant {
        Self::from_plan_with_index(plan, media, None, uri, file_size)
    }

    /// Like [`StreamVariant::from_plan`], also reading RFC 6381 `codecs` from the container
    /// configuration stored in `index` when available.
    pub fn from_plan_with_index(
        plan: &CastPlan,
        media: &CastMedia,
        index: Option<&KeyframeIndex>,
        uri: impl Into<String>,
        file_size: u64,
    ) -> StreamVariant {
        let resolution = match &plan.video {
            VideoAction::Encode { width, height, .. } if *width > 0 && *height > 0 => {
                Some((*width, *height))
            }
            VideoAction::Copy => media
                .video
                .as_ref()
                .filter(|v| v.width > 0 && v.height > 0)
                .map(|v| (v.width, v.height)),
            _ => None,
        };
        let frame_rate = media
            .video
            .as_ref()
            .and_then(|v| v.fps)
            .filter(|f| f.is_finite() && *f > 0.0);
        let codecs = rfc6381_codecs_with_index(plan, media, index);
        let bandwidth = estimate_bandwidth(plan, media, file_size);

        StreamVariant {
            bandwidth,
            codecs,
            resolution,
            frame_rate,
            uri: uri.into(),
        }
    }
}

/// HLS multivariant (master) playlist with stream variants and WebVTT subtitle renditions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MultivariantPlaylist {
    pub variants: Vec<StreamVariant>,
    pub subtitles: Vec<SubtitleRendition>,
    /// Emit `#EXT-X-INDEPENDENT-SEGMENTS` only when segment production guarantees every segment
    /// begins with an independently decodable keyframe.
    pub independent_segments: bool,
}

impl MultivariantPlaylist {
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "#EXTM3U");
        let _ = writeln!(out, "#EXT-X-VERSION:6");
        if self.independent_segments {
            let _ = writeln!(out, "#EXT-X-INDEPENDENT-SEGMENTS");
        }

        let has_subs = !self.subtitles.is_empty();
        for sub in &self.subtitles {
            let name = sanitize_attr(&sub.name);
            let uri = sanitize_attr(&sub.uri);
            let default = yes_no(sub.default);
            let autoselect = yes_no(sub.autoselect);
            let _ = write!(
                out,
                "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"{name}\",DEFAULT={default},AUTOSELECT={autoselect},FORCED=NO"
            );
            if let Some(lang) = sub.language.as_deref().filter(|l| !l.trim().is_empty()) {
                let lang = sanitize_attr(lang);
                let _ = write!(out, ",LANGUAGE=\"{lang}\"");
            }
            let _ = writeln!(out, ",URI=\"{uri}\"");
        }

        for v in &self.variants {
            let _ = write!(out, "#EXT-X-STREAM-INF:BANDWIDTH={}", v.bandwidth.max(1));
            if let Some(codecs) = v.codecs.as_deref().filter(|c| !c.is_empty()) {
                let clean = sanitize_attr(codecs);
                let _ = write!(out, ",CODECS=\"{clean}\"");
            }
            if let Some((w, h)) = v.resolution
                && w > 0
                && h > 0
            {
                let _ = write!(out, ",RESOLUTION={w}x{h}");
            }
            if let Some(fps) = v.frame_rate
                && fps.is_finite()
                && fps > 0.0
            {
                let _ = write!(out, ",FRAME-RATE={fps:.3}");
            }
            if has_subs {
                let _ = write!(out, ",SUBTITLES=\"subs\"");
            }
            let _ = writeln!(out);
            let uri = sanitize_line(&v.uri);
            let _ = writeln!(out, "{uri}");
        }

        out
    }
}

/// RFC 6381 `CODECS` attribute for `plan` applied to `media` without container configuration.
/// Only unparameterized or fixed-encoder audio codecs are returned; streams whose profile/level
/// are unknown return `None`.
pub fn rfc6381_codecs(plan: &CastPlan, media: &CastMedia) -> Option<String> {
    rfc6381_codecs_with_index(plan, media, None)
}

/// RFC 6381 `CODECS` attribute for `plan` applied to `media`, using real container configuration
/// (`avcC`, `hvcC`, `esds`, Matroska `CodecPrivate`) from `index` when available. Never guesses a
/// profile or level: returns `None` if any active stream lacks a verified codec string.
pub fn rfc6381_codecs_with_index(
    plan: &CastPlan,
    media: &CastMedia,
    index: Option<&KeyframeIndex>,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::with_capacity(2);
    if media.video.is_some() {
        let vc = match &plan.video {
            // Re-encoded video does not pin profile/level in ffmpeg args; never guess.
            VideoAction::Encode { .. } => return None,
            VideoAction::Copy => index.and_then(|i| i.video_codec.clone())?,
        };
        parts.push(vc);
    }

    let ac = match &plan.audio {
        AudioAction::None => None,
        AudioAction::Encode {
            codec: OutAudio::Aac,
            ..
        } => Some("mp4a.40.2".to_string()),
        AudioAction::Encode {
            codec: OutAudio::Ac3,
            ..
        } => Some("ac-3".to_string()),
        AudioAction::Copy { track_id } => {
            let pos = media.audio.iter().position(|a| a.id == *track_id)?;
            let track = &media.audio[pos];
            let from_cfg = index.and_then(|i| i.audio_codecs.get(pos).and_then(|c| c.clone()));
            let exact = from_cfg.or_else(|| match track.codec {
                AudioCodec::Ac3 => Some("ac-3".into()),
                AudioCodec::Eac3 => Some("ec-3".into()),
                AudioCodec::Mp3 => Some("mp4a.40.34".into()),
                AudioCodec::Opus => Some("Opus".into()),
                AudioCodec::Flac => Some("fLaC".into()),
                _ => None,
            });
            Some(exact?)
        }
    };
    if let Some(ac) = ac {
        parts.push(ac);
    }

    (!parts.is_empty()).then(|| parts.join(","))
}

fn estimate_bandwidth(plan: &CastPlan, media: &CastMedia, file_size: u64) -> u64 {
    let audio_bps = match &plan.audio {
        AudioAction::None => 0,
        AudioAction::Encode {
            codec: OutAudio::Aac,
            ..
        } => 192_000,
        AudioAction::Encode {
            codec: OutAudio::Ac3,
            ..
        } => 448_000,
        AudioAction::Copy { .. } => 320_000,
    };
    match &plan.video {
        VideoAction::Encode { codec, height, .. } => video_bitrate(*codec, *height) + audio_bps,
        VideoAction::Copy => {
            if let Some(dur) = media.duration.filter(|d| *d > 0.0)
                && file_size > 0
            {
                // Without per-segment byte sizes, scale whole-file average by COPY_PEAK_FACTOR
                // as a conservative peak segment bitrate for VBR streams.
                (((file_size as f64 * 8.0) / dur) * COPY_PEAK_FACTOR)
                    .round()
                    .max(1.0) as u64
            } else {
                25_000_000 + audio_bps
            }
        }
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "YES" } else { "NO" }
}

fn sanitize_attr(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '"' && c != '\r' && c != '\n')
        .collect()
}

fn sanitize_line(s: &str) -> String {
    s.chars().filter(|&c| c != '\r' && c != '\n').collect()
}
