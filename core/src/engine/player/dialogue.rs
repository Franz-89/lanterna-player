//! The dialogue-clarity audio filter.

pub(super) const DIALOGUE_FILTER_LABEL: &str = "@lanterna-dialogue";

/// Compression and limiting for clearer dialogue. Still needs a listening test.
pub(super) const DIALOGUE_COMPRESSOR: &str = "@lanterna-dialogue:lavfi=[acompressor=threshold=0.125:ratio=4:attack=10:release=100:makeup=2,\
    alimiter=limit=0.95:level=false:latency=true]";

/// Centre-weighted stereo downmix with compression and limiting. Still needs a listening test.
pub(super) const DIALOGUE_STEREO_DOWNMIX: &str = "@lanterna-dialogue:lavfi=[\
    pan=stereo|FL=FC+0.30*FL+0.30*BL+0.30*SL|FR=FC+0.30*FR+0.30*BR+0.30*SR,\
    acompressor=threshold=0.125:ratio=4:attack=10:release=100:makeup=2,alimiter=limit=0.95:level=false:latency=true]";

pub(super) const AUDIO_SOURCE_CHANNELS: &str = "audio-params/channel-count";

pub(super) const AUDIO_OUTPUT_CHANNELS: &str = "audio-out-params/channel-count";

pub(super) fn dialogue_filter(
    enabled: bool,
    source_channels: Option<i64>,
    output_channels: Option<i64>,
) -> Option<&'static str> {
    if !enabled {
        None
    } else if source_channels.is_some_and(|n| n > 2) && output_channels == Some(2) {
        Some(DIALOGUE_STEREO_DOWNMIX)
    } else {
        Some(DIALOGUE_COMPRESSOR)
    }
}
