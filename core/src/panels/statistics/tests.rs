use super::*;
use crate::panels::settings::{PanelKind, PanelTexts, SettingsPanel};
use crate::panels::tests::{setting, t};

fn snapshot() -> PlaybackStatistics {
    PlaybackStatistics {
        source: "https://user:secret@example.com/a/v.mp4?token=abc#t=3".into(),
        container: Some("mov,mp4,m4a,3gp,3g2,mj2".into()),
        video_codec: Some("h264".into()),
        audio_codec: Some("aac".into()),
        resolution: Some((1920, 1080)),
        fps: Some(23.976),
        hdr: Some(true),
        transfer: Some("pq".into()),
        dolby_vision: Some(true),
        dolby_vision_profile: Some(8),
        video_bitrate: Some(4_500_000.0),
        audio_bitrate: Some(128_000.0),
        hardware_decoder: Some("no".into()),
        decoder_dropped_frames: Some(2),
        output_dropped_frames: Some(0),
        av_sync_seconds: Some(0.0042),
        audio_output: Some("pipewire / auto / floatp".into()),
    }
}

fn panel(rows: Vec<Row>, height: f32) -> SettingsPanel {
    let texts = PanelTexts {
        text: t,
        note_height: std::rc::Rc::new(|_, _| 16.0),
        setting: setting(),
    };
    SettingsPanel::new(PanelKind::Statistics, rows, height, texts)
}

fn value(rows: &[Row], id: RowId) -> String {
    match &rows.iter().find(|r| r.id == id).unwrap().control {
        Control::Info { value } => value.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_copy_button_comes_first() {
    let ids: Vec<RowId> = statistics_rows(None, &t).iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            RowId::StatisticsCopy,
            RowId::StatisticsSource,
            RowId::StatisticsContainer,
            RowId::StatisticsVideoCodec,
            RowId::StatisticsAudioCodec,
            RowId::StatisticsResolution,
            RowId::StatisticsFps,
            RowId::StatisticsHdr,
            RowId::StatisticsDolbyVision,
            RowId::StatisticsBitrate,
            RowId::StatisticsHwdec,
            RowId::StatisticsDecoderDropped,
            RowId::StatisticsOutputDropped,
            RowId::StatisticsAvSync,
            RowId::StatisticsAudioOutput,
        ]
    );
}

#[test]
fn without_a_snapshot_every_fact_is_a_dash_and_the_button_is_off() {
    let rows = statistics_rows(None, &t);
    assert!(rows[0].is_disabled(0));
    for row in &rows[1..] {
        assert!(
            matches!(&row.control, Control::Info { value } if value == "\u{2014}"),
            "{:?}",
            row.id
        );
    }
}

#[test]
fn a_snapshot_is_formatted_for_reading() {
    let s = snapshot();
    let rows = statistics_rows(Some(&s), &t);
    assert!(!rows[0].is_disabled(0));
    assert_eq!(
        value(&rows, RowId::StatisticsResolution),
        "1920 \u{d7} 1080"
    );
    assert_eq!(value(&rows, RowId::StatisticsFps), "23.976 fps");
    assert_eq!(
        value(&rows, RowId::StatisticsHdr),
        format!("{} (pq)", t("setting_yes"))
    );
    assert_eq!(
        value(&rows, RowId::StatisticsDolbyVision),
        format!("{} (P8)", t("setting_yes"))
    );
    assert_eq!(
        value(&rows, RowId::StatisticsBitrate),
        "4500 kb/s / 128 kb/s"
    );
    assert_eq!(
        value(&rows, RowId::StatisticsHwdec),
        t("statistics_software")
    );
    assert_eq!(value(&rows, RowId::StatisticsAvSync), "+4.2 ms");
}

#[test]
fn the_shown_source_and_the_copied_report_carry_no_credentials_or_query() {
    let rows = statistics_rows(Some(&snapshot()), &t);
    assert_eq!(
        value(&rows, RowId::StatisticsSource),
        "https://example.com/a/v.mp4"
    );
    let text = statistics_report(&rows, &t, "\n");
    for secret in ["user", "secret", "token", "abc", "#t=3"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    assert!(text.starts_with(&format!("{}\n", t("statistics_title"))));
    assert!(text.contains(&format!(
        "{}: https://example.com/a/v.mp4\n",
        t("statistics_source")
    )));
    // The button is not a fact: it is not in the report.
    assert!(!text.contains(t("statistics_report")));
}

#[test]
fn the_statistics_panel_has_no_footnote_and_scrolls_when_the_window_is_short() {
    let tall = panel(statistics_rows(None, &t), 2000.0);
    assert_eq!(tall.max_scroll(), 0.0);
    let mut short = panel(statistics_rows(None, &t), 300.0);
    assert!(short.max_scroll() > 0.0);
    short.scroll_by(1.0e6);
    assert_eq!(short.scroll, short.max_scroll());
    short.set_height(2000.0);
    assert_eq!(short.scroll, 0.0);
}

#[test]
fn replacing_the_rows_keeps_the_scroll_and_a_focus_that_exists() {
    let mut p = panel(statistics_rows(None, &t), 300.0);
    p.scroll_by(120.0);
    p.set_rows(statistics_rows(Some(&snapshot()), &t));
    assert_eq!(p.scroll, 120.0);
    assert_eq!(p.focus, crate::panels::settings::Stop::Row(0));
    // The info rows are not stops: only the close button and the copy button.
    assert_eq!(p.stops().len(), 2);
}
