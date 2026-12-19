//! Bitrates and the length estimate of a converted stream.

use super::*;

/// Video bitrate (bits per second) of a converted stream: H.264 4.5 Mb/s at 720p, 8 at 1080p, 20 at 2160p
/// (3 up to 576p); HEVC needs 60 % of that.
pub fn video_bitrate(codec: OutVideo, height: u32) -> u64 {
    let h264 = match height {
        0..=576 => 3_000_000,
        577..=720 => 4_500_000,
        721..=1080 => 8_000_000,
        _ => 20_000_000,
    };
    match codec {
        OutVideo::H264 => h264,
        OutVideo::Hevc => (h264 as f64 * HEVC_FACTOR) as u64,
    }
}

/// Bitrate of a copied audio track when only its codec is known: the usual maximum, so the estimate errs high.
fn copied_audio_bps(codec: &AudioCodec) -> u64 {
    match codec {
        AudioCodec::Aac | AudioCodec::Mp3 | AudioCodec::Opus | AudioCodec::Vorbis => 320_000,
        AudioCodec::Ac3 => 640_000,
        AudioCodec::Eac3 => 1_024_000,
        AudioCodec::Dts | AudioCodec::DtsHd => 1_536_000,
        _ => 1_536_000,
    }
}

pub(super) fn chosen_audio<'a>(
    plan: &CastPlan,
    media: &'a CastMedia,
) -> Option<&'a super::super::media::AudioStream> {
    let id = match &plan.audio {
        AudioAction::Copy { track_id } | AudioAction::Encode { track_id, .. } => *track_id,
        AudioAction::None => return None,
    };
    media.audio.iter().find(|a| a.id == id)
}

/// Bits per second of the audio in the output.
fn out_audio_bps(plan: &CastPlan, media: &CastMedia) -> u64 {
    match &plan.audio {
        AudioAction::None => 0,
        AudioAction::Encode {
            codec: OutAudio::Aac,
            ..
        } => AAC_BPS,
        AudioAction::Encode {
            codec: OutAudio::Ac3,
            ..
        } => AC3_BPS,
        AudioAction::Copy { .. } => {
            chosen_audio(plan, media).map_or(1_536_000, |a| copied_audio_bps(&a.codec))
        }
    }
}

/// True when the output is audio only (a plain AAC stream in ADTS, not MPEG-TS).
pub fn is_audio_only(media: &CastMedia) -> bool {
    media.video.is_none()
}

/// MIME type of the live stream of `media`.
pub fn live_mime(media: &CastMedia) -> &'static str {
    if is_audio_only(media) {
        MIME_AUDIO
    } else {
        MIME_VIDEO
    }
}

/// Length announced for the stream (`Content-Length`). It must be larger than the real stream: a TV that is
/// promised fewer bytes than arrive drops the end, while one that is promised more just sees the connection
/// close early (and byte positions are mapped to times with this same number, so they stay consistent).
///
/// * Copied video: the whole file size (the video is most of it; the other audio tracks and subtitles it
///   contains only add margin), plus the audio we re-encode, plus 8 % for the TS packaging.
/// * Converted video: (video bitrate + audio bitrate) x duration, plus 15 % (see [`CONVERT_MARGIN`]).
/// * Audio only: audio bitrate x duration, plus 8 % for the ADTS headers.
pub fn estimate_len(plan: &CastPlan, media: &CastMedia, file_size: u64) -> u64 {
    let duration = media
        .duration
        .filter(|d| *d > 0.0)
        .unwrap_or(UNKNOWN_DURATION);
    let audio_bytes = audio_only_bytes(plan, media, duration);
    let bytes = match &plan.video {
        _ if is_audio_only(media) => audio_bytes * REMUX_MARGIN,
        VideoAction::Copy => {
            let video = if file_size > 0 {
                file_size as f64
            } else {
                duration * UNKNOWN_COPY_BYTES_PER_SEC
            };
            // A copied audio track is inside the file size already.
            let extra = if matches!(plan.audio, AudioAction::Encode { .. }) {
                audio_bytes
            } else {
                0.0
            };
            (video + extra) * REMUX_MARGIN
        }
        VideoAction::Encode { codec, height, .. } => {
            (duration * video_bitrate(*codec, *height) as f64 / 8.0 + audio_bytes) * CONVERT_MARGIN
        }
    };
    bytes.ceil().max(1.0) as u64
}

fn audio_only_bytes(plan: &CastPlan, media: &CastMedia, duration: f64) -> f64 {
    duration * out_audio_bps(plan, media) as f64 / 8.0
}
