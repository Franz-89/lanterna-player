use super::*;
use lanterna_core::engine::player::PlaybackStatistics;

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

fn value(rows: &[Row], id: RowId) -> String {
    match &rows.iter().find(|r| r.id == id).unwrap().control {
        Control::Info { value } => value.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_rows_follow_the_windows_order_with_the_copy_button_first() {
    let ids: Vec<RowId> = statistics_rows(None).iter().map(|r| r.id).collect();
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
    let rows = statistics_rows(None);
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
fn a_snapshot_is_formatted_like_the_windows_panel() {
    let s = snapshot();
    let rows = statistics_rows(Some(&s));
    assert!(!rows[0].is_disabled(0));
    assert_eq!(
        value(&rows, RowId::StatisticsResolution),
        "1920 \u{d7} 1080"
    );
    assert_eq!(value(&rows, RowId::StatisticsFps), "23.976 fps");
    assert_eq!(
        value(&rows, RowId::StatisticsHdr),
        format!("{} (pq)", i18n::setting_yes())
    );
    assert_eq!(
        value(&rows, RowId::StatisticsDolbyVision),
        format!("{} (P8)", i18n::setting_yes())
    );
    assert_eq!(
        value(&rows, RowId::StatisticsBitrate),
        "4500 kb/s / 128 kb/s"
    );
    assert_eq!(
        value(&rows, RowId::StatisticsHwdec),
        i18n::text(Key::StatisticsSoftware)
    );
    assert_eq!(value(&rows, RowId::StatisticsAvSync), "+4.2 ms");
}

#[test]
fn the_shown_source_and_the_copied_report_carry_no_credentials_or_query() {
    let rows = statistics_rows(Some(&snapshot()));
    assert_eq!(
        value(&rows, RowId::StatisticsSource),
        "https://example.com/a/v.mp4"
    );
    let text = report(&rows);
    for secret in ["user", "secret", "token", "abc", "#t=3"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    assert!(text.starts_with(&format!("{}\n", i18n::text(Key::StatisticsTitle))));
    assert!(text.contains(&format!(
        "{}: https://example.com/a/v.mp4\n",
        i18n::text(Key::StatisticsSource)
    )));
    // The button is not a fact: it is not in the report.
    assert!(!text.contains(i18n::text(Key::StatisticsReport)));
}

#[test]
fn a_snapshot_belongs_to_the_load_it_was_read_for_not_to_the_same_path() {
    let first = Instant::now();
    let second = first + Duration::from_millis(5);
    assert!(snapshot_is_current(Some(first), Some(first)));
    assert!(!snapshot_is_current(Some(first), Some(second)));
    assert!(!snapshot_is_current(None, None));
    assert!(!snapshot_is_current(Some(first), None));
}

#[test]
fn the_statistics_panel_has_no_footnote_and_scrolls_when_the_window_is_short() {
    let tall = SettingsPanel::statistics(statistics_rows(None), 2000.0);
    assert_eq!(tall.max_scroll(), 0.0);
    let mut short = SettingsPanel::statistics(statistics_rows(None), 300.0);
    assert!(short.max_scroll() > 0.0);
    short.scroll_by(1.0e6);
    assert_eq!(short.scroll, short.max_scroll());
    short.set_height(2000.0);
    assert_eq!(short.scroll, 0.0);
}

#[test]
fn replacing_the_rows_keeps_the_scroll_and_a_focus_that_exists() {
    let mut p = SettingsPanel::statistics(statistics_rows(None), 300.0);
    p.scroll_by(120.0);
    p.set_rows(statistics_rows(Some(&snapshot())));
    assert_eq!(p.scroll, 120.0);
    assert_eq!(p.focus, crate::panels::settings::Stop::Row(0));
    // The info rows are not stops: only the close button and the copy button.
    assert_eq!(p.stops().len(), 2);
}
