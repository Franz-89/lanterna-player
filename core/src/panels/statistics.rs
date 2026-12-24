//! The rows of the statistics panel: technical facts about the open file, with a button that copies them.

use super::settings::{Control, Row, RowId};
use super::text::yes_no;
use crate::engine::player::PlaybackStatistics;
use crate::input::Texts;

/// A fact the player does not have.
const MISSING: &str = "\u{2014}";

fn bitrate(value: Option<f64>) -> String {
    value.map_or_else(|| MISSING.into(), |n| format!("{:.0} kb/s", n / 1000.0))
}

/// The copy button, then one read-only row for each fact. Without a snapshot (before the first reading and while
/// another file loads) every fact is a dash and the button is off.
pub fn statistics_rows(stats: Option<&PlaybackStatistics>, text: Texts) -> Vec<Row> {
    let row = |id, label, value: Option<String>| {
        Row::info(id, text(label), value.unwrap_or_else(|| MISSING.into()))
    };
    let get = |read: fn(&PlaybackStatistics) -> Option<String>| stats.and_then(read);
    // A yes with what makes it one, `Yes (pq)`.
    let detailed = |value: bool, detail: Option<String>| match detail.filter(|_| value) {
        Some(detail) => format!("{} ({detail})", yes_no(text, value)),
        None => yes_no(text, value).to_owned(),
    };
    use RowId::*;
    vec![
        Row::new(
            StatisticsCopy,
            text("statistics_report"),
            Control::Action {
                value: String::new(),
                button: text("statistics_copy"),
                enabled: stats.is_some(),
            },
        ),
        row(
            StatisticsSource,
            "statistics_source",
            get(|s| Some(s.source_label())),
        ),
        row(
            StatisticsContainer,
            "statistics_container",
            get(|s| s.container.clone()),
        ),
        row(
            StatisticsVideoCodec,
            "statistics_video_codec",
            get(|s| s.video_codec.clone()),
        ),
        row(
            StatisticsAudioCodec,
            "statistics_audio_codec",
            get(|s| s.audio_codec.clone()),
        ),
        row(
            StatisticsResolution,
            "statistics_resolution",
            get(|s| s.resolution.map(|(w, h)| format!("{w} \u{00d7} {h}"))),
        ),
        row(
            StatisticsFps,
            "statistics_fps",
            get(|s| s.fps.map(|v| format!("{v:.3} fps"))),
        ),
        row(
            StatisticsHdr,
            "statistics_hdr",
            stats.and_then(|s| s.hdr.map(|hdr| detailed(hdr, s.transfer.clone()))),
        ),
        row(
            StatisticsDolbyVision,
            "statistics_dolby_vision",
            stats.and_then(|s| {
                let profile = s.dolby_vision_profile.map(|p| format!("P{p}"));
                s.dolby_vision.map(|dv| detailed(dv, profile))
            }),
        ),
        row(
            StatisticsBitrate,
            "statistics_bitrate",
            get(|s| {
                Some(format!(
                    "{} / {}",
                    bitrate(s.video_bitrate),
                    bitrate(s.audio_bitrate)
                ))
            }),
        ),
        row(
            StatisticsHwdec,
            "statistics_hwdec",
            stats
                .and_then(|s| s.hardware_decoder.as_deref())
                // `no` is how mpv says that the processor decodes.
                .map(|driver| match driver {
                    "no" => text("statistics_software").to_owned(),
                    _ => driver.to_owned(),
                }),
        ),
        row(
            StatisticsDecoderDropped,
            "statistics_decoder_dropped",
            get(|s| s.decoder_dropped_frames.map(|n| n.to_string())),
        ),
        row(
            StatisticsOutputDropped,
            "statistics_output_dropped",
            get(|s| s.output_dropped_frames.map(|n| n.to_string())),
        ),
        row(
            StatisticsAvSync,
            "statistics_av_sync",
            get(|s| s.av_sync_seconds.map(|n| format!("{:+.1} ms", n * 1000.0))),
        ),
        row(
            StatisticsAudioOutput,
            "statistics_audio_output",
            get(|s| s.audio_output.clone()),
        ),
    ]
}

/// The report the button copies: the title, then one `label: value` line for each fact as shown (so the source never
/// carries credentials or a query), each ended by `newline`.
pub fn statistics_report(rows: &[Row], text: Texts, newline: &str) -> String {
    let facts = rows.iter().filter_map(|row| match &row.control {
        Control::Info { value } => Some(format!("{}: {value}", row.label)),
        _ => None,
    });
    std::iter::once(text("statistics_title").to_owned())
        .chain(facts)
        .flat_map(|line| [line, newline.to_owned()])
        .collect()
}

#[cfg(test)]
mod tests;
