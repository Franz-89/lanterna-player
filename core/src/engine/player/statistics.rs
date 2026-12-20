//! On-demand playback diagnostics read from libmpv.

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackStatistics {
    /// Full source identity for matching a snapshot to the loaded file.
    pub source: String,
    pub container: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub resolution: Option<(i64, i64)>,
    pub fps: Option<f64>,
    pub hdr: Option<bool>,
    pub transfer: Option<String>,
    pub dolby_vision: Option<bool>,
    pub dolby_vision_profile: Option<i64>,
    pub video_bitrate: Option<f64>,
    pub audio_bitrate: Option<f64>,
    pub hardware_decoder: Option<String>,
    pub decoder_dropped_frames: Option<i64>,
    pub output_dropped_frames: Option<i64>,
    pub av_sync_seconds: Option<f64>,
    pub audio_output: Option<String>,
}

impl PlaybackStatistics {
    /// Source as displayed in diagnostics and copied in the report.
    pub fn source_label(&self) -> String {
        address::log_label(&self.source)
    }
}

impl Player {
    /// Returns current diagnostics. Run on a worker, as property reads can block.
    pub fn statistics(&self) -> Result<Option<PlaybackStatistics>> {
        let s = self.alive()?;
        let (source, generation) = {
            let f = lock(&s.file);
            if !f.loaded {
                return Ok(None);
            }
            let source = f
                .address
                .clone()
                .or_else(|| f.preview.as_ref().map(|p| p.identity.clone()));
            (source, f.generation)
        };
        let mpv = &s.mpv;
        let string = |name| mpv.get_property_string(name).ok().filter(|v| !v.is_empty());
        let int = |name| mpv.get_property_i64(name).ok();
        let number = |name| mpv.get_property_f64(name).ok().filter(|v| v.is_finite());
        let params = mpv
            .get_property_node("video-dec-params")
            .unwrap_or(MpvNode::None);
        let param = |name| params.get(name).and_then(MpvNode::as_str);
        let transfer = param("gamma");
        let dolby_profile = int("current-tracks/video/dolby-vision-profile");
        let dolby = dolby_profile.is_some() || param("colormatrix") == Some("dolbyvision");
        let audio_output = string("current-ao").map(|driver| {
            let device = string("audio-device").filter(|v| v != "auto");
            let format = string("audio-out-params/format");
            [Some(driver), device, format]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" / ")
        });
        let statistics = PlaybackStatistics {
            source: source.or_else(|| string("path")).unwrap_or_default(),
            container: string("file-format"),
            video_codec: string("current-tracks/video/codec"),
            audio_codec: string("current-tracks/audio/codec"),
            resolution: int("width")
                .zip(int("height"))
                .filter(|(w, h)| *w > 0 && *h > 0),
            fps: number("container-fps").or_else(|| number("estimated-vf-fps")),
            hdr: transfer
                .map(|t| dolby || matches!(t, "pq" | "hlg" | "smpte2084" | "arib-std-b67")),
            transfer: transfer.map(str::to_owned),
            dolby_vision: (transfer.is_some() || dolby).then_some(dolby),
            dolby_vision_profile: dolby_profile,
            video_bitrate: number("video-bitrate"),
            audio_bitrate: number("audio-bitrate"),
            hardware_decoder: string("hwdec-current"),
            decoder_dropped_frames: int("decoder-frame-drop-count"),
            output_dropped_frames: int("frame-drop-count"),
            av_sync_seconds: number("avsync"),
            audio_output,
        };
        let f = lock(&s.file);
        Ok((f.loaded && f.generation == generation).then_some(statistics))
    }
}
