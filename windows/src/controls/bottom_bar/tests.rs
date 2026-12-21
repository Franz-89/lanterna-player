use super::*;

#[test]
fn seek_track_shows_the_pending_marker_and_the_completed_range() {
    let mut bar = BottomBar::new();
    let mut view = BarView {
        duration: 100.0,
        has_media: true,
        ab_loop: AbLoop::Point(25.0),
        ..BarView::default()
    };
    let points = |b: &BottomBar| {
        b.widget(WidgetId::Seek)
            .unwrap()
            .slider()
            .unwrap()
            .loop_points
    };
    assert!(bar.apply_view(&view));
    assert_eq!(points(&bar), Some((0.25, None)));
    view.ab_loop = AbLoop::Range(25.0, 75.0);
    assert!(bar.apply_view(&view));
    assert_eq!(points(&bar), Some((0.25, Some(0.75))));
    view.ab_loop = AbLoop::Off;
    assert!(bar.apply_view(&view));
    assert_eq!(points(&bar), None);
}

fn rect_of(l: &[(WidgetId, Rect)], id: WidgetId) -> Option<Rect> {
    l.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
}

/// The bottom-row widgets, left to right, do not overlap and stay within a bar of `width`.
fn assert_row_fits<'a>(width: f32, rects: impl Iterator<Item = &'a (WidgetId, Rect)>) {
    let mut ordered: Vec<_> = rects.collect();
    ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
    let mut prev_right = 0.0f32;
    for (id, r) in &ordered {
        assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
        assert!(
            r.right() <= width + 0.01,
            "{id:?} exceeds the bar at width {width}"
        );
        prev_right = r.right();
    }
}

#[test]
fn two_row_layout_places_seek_above_controls_and_never_overlaps() {
    for width in [
        960.0f32,
        800.0,
        640.0,
        560.0,
        448.0,
        theme::BAR_TWO_ROW_MIN_W,
    ] {
        let l = compute_layout_with(width, BarMode::Full, true);
        let seek = rect_of(&l, WidgetId::Seek).unwrap();
        assert_eq!(seek.x, theme::BAR_PAD);
        assert!((seek.w - (width - 2.0 * theme::BAR_PAD)).abs() < 0.01);
        assert!(seek.bottom() <= theme::BAR_TOP_PAD + theme::BAR_PROGRESS_ROW_H);

        let bottom_row: Vec<_> = l
            .iter()
            .filter(|(id, _)| *id != WidgetId::Seek)
            .copied()
            .collect();
        for (id, r) in &bottom_row {
            assert!(
                r.y >= seek.bottom(),
                "{id:?} overlaps seek row at width {width}"
            );
            assert!(
                r.bottom() <= theme::BAR_TWO_ROW_H - theme::BAR_BOTTOM_PAD + 0.01,
                "{id:?} exceeds bar bottom at width {width}"
            );
        }
        assert_row_fits(width, bottom_row.iter());
    }
}

#[test]
fn narrow_bar_hides_in_exact_order_and_keeps_core_controls() {
    // At wide width with all options enabled: Chapter, Next, Pip, Cast are all present.
    let full = compute_layout_params(&LayoutParams {
        width: 960.0,
        has_playlist: true,
        has_chapter: true,
        pip_allowed: true,
        cast: true,
        ..LayoutParams::default()
    });
    for id in [
        WidgetId::Chapter,
        WidgetId::Next,
        WidgetId::Pip,
        WidgetId::Cast,
    ] {
        assert!(rect_of(&full, id).is_some(), "{id:?} should fit at 960");
    }

    // Walk down from 960 to BAR_TWO_ROW_MIN_W and verify hiding order:
    // 1. Chapter, 2. Next, 3. Pip, 4. Cast; PlayPause, Mute, Time, Subtitles, Settings, Fullscreen stay.
    let mut dropped_order: Vec<WidgetId> = Vec::new();
    let watched = [
        WidgetId::Chapter,
        WidgetId::Next,
        WidgetId::Pip,
        WidgetId::Cast,
    ];
    for w in (theme::BAR_TWO_ROW_MIN_W as i32..=960).rev() {
        let width = w as f32;
        for expand in [0.0f32, 1.0] {
            let l = compute_layout_params(&LayoutParams {
                width,
                has_playlist: true,
                has_chapter: true,
                pip_allowed: true,
                cast: true,
                volume_expand_t: expand,
                ..LayoutParams::default()
            });
            assert_row_fits(width, l.iter().filter(|(id, _)| *id != WidgetId::Seek));
            for must_stay in [
                WidgetId::PlayPause,
                WidgetId::Mute,
                WidgetId::Time,
                WidgetId::Subtitles,
                WidgetId::Settings,
                WidgetId::Fullscreen,
            ] {
                assert!(
                    rect_of(&l, must_stay).is_some(),
                    "{must_stay:?} dropped at width {width}"
                );
            }
            if expand == 0.0 {
                for &id in &watched {
                    if rect_of(&l, id).is_none() && !dropped_order.contains(&id) {
                        dropped_order.push(id);
                    }
                }
            }
        }
    }
    assert_eq!(dropped_order, watched);
}

#[test]
fn audio_controls_fit_at_minimum_width_using_same_groups() {
    let cover = theme::AUDIO_CLIENT_H as f32 - 2.0 * theme::AUDIO_PAD;
    let width = theme::AUDIO_TWO_ROW_MIN_W as f32 - cover - 3.0 * theme::AUDIO_PAD;
    let layout = compute_layout_params(&LayoutParams {
        width,
        mode: BarMode::Audio,
        has_playlist: true,
        has_chapter: true,
        pip_allowed: true,
        cast: true,
        ..LayoutParams::default()
    });
    // Audio mode never shows CC, Settings, Pip, Fullscreen or Chapter.
    for omitted in [
        WidgetId::Subtitles,
        WidgetId::Settings,
        WidgetId::Pip,
        WidgetId::Fullscreen,
        WidgetId::Chapter,
    ] {
        assert!(rect_of(&layout, omitted).is_none(), "{omitted:?} in audio");
    }
    assert!(rect_of(&layout, WidgetId::Seek).is_some());
    assert!(rect_of(&layout, WidgetId::PlayPause).is_some());
    assert!(rect_of(&layout, WidgetId::Mute).is_some());
    assert!(rect_of(&layout, WidgetId::Time).is_some());
    for (i, (id, r)) in layout.iter().enumerate() {
        assert!(r.x >= 0.0 && r.right() <= width && r.y >= 0.0 && r.bottom() <= theme::AUDIO_BAR_H);
        for (other, s) in &layout[..i] {
            assert!(
                r.right() <= s.x || s.right() <= r.x || r.bottom() <= s.y || s.bottom() <= r.y,
                "{id:?} overlaps {other:?}"
            );
        }
    }
}

#[test]
fn cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible, "no TV known");
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        cast_available: true,
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.widget(WidgetId::Cast).unwrap().active);
    assert!(bar.focus_order().contains(&WidgetId::Cast));
    v.casting = true;
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().active);
    assert!(matches!(
        bar.widget(WidgetId::Cast).unwrap().kind,
        Kind::IconButton {
            icon: Icon::CastConnected,
            ..
        }
    ));
    v.cast_available = false;
    v.casting = false;
    assert!(bar.apply_view(&v));
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.focus_order().contains(&WidgetId::Cast));
}

#[test]
fn next_and_chapter_appear_only_when_present() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 120.0,
        has_playlist: false,
        chapter_name: None,
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Next).unwrap().visible);
    assert!(!bar.widget(WidgetId::Chapter).unwrap().visible);

    v.has_playlist = true;
    v.chapter_name = Some("Opening".into());
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Next).unwrap().visible);
    assert!(bar.widget(WidgetId::Chapter).unwrap().visible);
    assert!(matches!(
        &bar.widget(WidgetId::Chapter).unwrap().kind,
        Kind::Label { text, .. } if text == "Opening"
    ));
}

#[test]
fn volume_slider_collapses_until_expanded_and_a11y_keeps_it() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 60.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    assert!(bar.a11y_order().contains(&WidgetId::Volume));
    let time_x_collapsed = bar.widget(WidgetId::Time).unwrap().rect.x;
    assert!(bar.set_volume_expand(1.0));
    assert!(bar.widget(WidgetId::Volume).unwrap().visible);
    let time_x_expanded = bar.widget(WidgetId::Time).unwrap().rect.x;
    assert!(time_x_expanded > time_x_collapsed);

    // Near-zero tolerance never drops the exact collapsed (or expanded) endpoint.
    assert!(bar.set_volume_expand(5e-5));
    assert!(bar.set_volume_expand(0.0));
    assert_eq!(bar.volume_expand_t(), 0.0);
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);

    assert!(bar.set_volume_expand(1.0 - 5e-5));
    assert!(bar.set_volume_expand(1.0));
    assert_eq!(bar.volume_expand_t(), 1.0);
}

#[test]
fn subtitles_button_reflects_track_presence_and_active_state() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        has_subtitles: false,
        subtitles_on: false,
        ..BarView::default()
    };
    bar.apply_view(&v);
    let cc = bar.widget(WidgetId::Subtitles).unwrap();
    assert!(!cc.enabled);
    assert!(!cc.active);
    assert!(matches!(
        cc.kind,
        Kind::IconButton {
            icon: Icon::ClosedCaptionDisabled,
            ..
        }
    ));

    v.has_subtitles = true;
    v.subtitles_on = true;
    bar.apply_view(&v);
    let cc = bar.widget(WidgetId::Subtitles).unwrap();
    assert!(cc.enabled);
    assert!(cc.active);
    assert!(matches!(
        cc.kind,
        Kind::IconButton {
            icon: Icon::ClosedCaption,
            ..
        }
    ));
}

#[test]
fn width_is_capped_and_margined() {
    assert_eq!(bar_width(2000.0, BarMode::Full), 960.0);
    assert_eq!(bar_width(500.0, BarMode::Full), 468.0);
    assert_eq!(bar_width(10.0, BarMode::Full), 0.0);
    assert_eq!(bar_width(400.0, BarMode::Pip), 240.0);
    assert_eq!(bar_width(200.0, BarMode::Pip), 184.0);
}

#[test]
fn view_drives_widgets_and_reports_changes() {
    let mut bar = BottomBar::new();
    let mut v = BarView {
        has_media: true,
        position: 30.0,
        duration: 120.0,
        buffered: 60.0,
        paused: false,
        volume: 100.0,
        has_playlist: true,
        has_next: true,
        has_subtitles: true,
        chapters: vec![0.0, 60.0],
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(!bar.apply_view(&v), "same view changes nothing");
    let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
    assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
    assert_eq!(seek.ticks, vec![0.0, 0.5]);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::IconButton {
            icon: Icon::Pause,
            ..
        }
    ));
    match &bar.widget(WidgetId::Time).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "0:30 / 2:00"),
        k => panic!("unexpected {k:?}"),
    }
    v.paused = true;
    v.show_remaining = true;
    assert!(bar.apply_view(&v));
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::IconButton {
            icon: Icon::PlayArrow,
            ..
        }
    ));
    match &bar.widget(WidgetId::Time).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "\u{2212}1:30 / 2:00"),
        k => panic!("unexpected {k:?}"),
    }
    v.ended = true;
    bar.apply_view(&v);
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::IconButton {
            icon: Icon::Replay,
            ..
        }
    ));
    v.volume = 30.0;
    bar.apply_view(&v);
    assert!(matches!(
        bar.widget(WidgetId::Mute).unwrap().kind,
        Kind::IconButton {
            icon: Icon::VolumeDown,
            ..
        }
    ));
    v.muted = true;
    bar.apply_view(&v);
    assert!(matches!(
        bar.widget(WidgetId::Mute).unwrap().kind,
        Kind::IconButton {
            icon: Icon::VolumeOff,
            ..
        }
    ));
    assert_eq!(
        bar.widget(WidgetId::Volume)
            .unwrap()
            .slider()
            .unwrap()
            .value,
        0.0
    );
}

#[test]
fn focus_order_follows_visual_reading_order() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 120.0,
        has_playlist: true,
        has_next: true,
        has_subtitles: true,
        cast_available: true,
        chapter_name: Some("Intro".into()),
        ..BarView::default()
    });
    assert_eq!(
        bar.focus_order(),
        vec![
            WidgetId::Seek,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
            WidgetId::Time,
            WidgetId::Chapter,
            WidgetId::Subtitles,
            WidgetId::Settings,
            WidgetId::Pip,
            WidgetId::Cast,
            WidgetId::Fullscreen,
        ]
    );
}

#[test]
fn picture_in_picture_bar_shows_three_controls() {
    let mut bar = BottomBar::new();
    bar.set_mode(BarMode::Pip);
    bar.set_width(184.0);
    let visible: Vec<_> = bar
        .widgets
        .iter()
        .filter(|w| w.visible)
        .map(|w| w.id)
        .collect();
    assert_eq!(
        visible,
        vec![WidgetId::PlayPause, WidgetId::Restore, WidgetId::Close]
    );
    let layout = compute_layout(184.0, BarMode::Pip);
    for (id, r) in &layout {
        assert!(r.x >= 0.0 && r.right() <= 184.0, "{id:?} fits");
    }
    bar.set_mode(BarMode::Full);
    bar.set_width(900.0);
    assert!(!bar.widget(WidgetId::Close).unwrap().visible);
}

#[test]
fn no_duration_disables_seeking_and_time_click() {
    let mut bar = BottomBar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 0.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
    assert!(!bar.widget(WidgetId::Time).unwrap().clickable);
    assert_eq!(bar.hit(300.0, 18.0), None);
}

#[test]
fn expanded_volume_slider_always_gets_full_width_when_speaker_hovers() {
    let l = compute_layout_params(&LayoutParams {
        width: theme::BAR_TWO_ROW_MIN_W,
        has_playlist: true,
        has_chapter: true,
        pip_allowed: true,
        cast: true,
        volume_expand_t: 1.0,
        time_w: 130.0,
        ..LayoutParams::default()
    });
    let vol = rect_of(&l, WidgetId::Volume).expect("slider gets room");
    assert!((vol.w - theme::BAR_VOLUME_W).abs() < 0.01);
    assert_row_fits(
        theme::BAR_TWO_ROW_MIN_W,
        l.iter().filter(|(id, _)| *id != WidgetId::Seek),
    );

    // Audio mode at minimum width fits a long time label and a full/usable slider together.
    let cover = theme::AUDIO_CLIENT_H as f32 - 2.0 * theme::AUDIO_PAD;
    let audio_w = theme::AUDIO_TWO_ROW_MIN_W as f32 - cover - 3.0 * theme::AUDIO_PAD;
    let audio = compute_layout_params(&LayoutParams {
        width: audio_w,
        mode: BarMode::Audio,
        has_playlist: true,
        cast: true,
        volume_expand_t: 1.0,
        time_w: 120.0,
        ..LayoutParams::default()
    });
    let audio_vol = rect_of(&audio, WidgetId::Volume).expect("audio slider gets room");
    let audio_time = rect_of(&audio, WidgetId::Time).expect("audio time gets room");
    assert!((audio_vol.w - 48.0).abs() < 0.01);
    assert!((audio_time.w - 120.0).abs() < 0.01);
    assert_row_fits(
        audio_w,
        audio.iter().filter(|(id, _)| *id != WidgetId::Seek),
    );

    let audio_long = compute_layout_params(&LayoutParams {
        width: audio_w,
        mode: BarMode::Audio,
        has_playlist: true,
        cast: true,
        volume_expand_t: 1.0,
        time_w: 140.0,
        ..LayoutParams::default()
    });
    let long_vol = rect_of(&audio_long, WidgetId::Volume).expect("audio slider stays usable");
    let long_time = rect_of(&audio_long, WidgetId::Time).expect("long time fits");
    assert!(long_vol.w >= 32.0);
    assert!((long_time.w - 140.0).abs() < 0.01);
    assert_row_fits(
        audio_w,
        audio_long.iter().filter(|(id, _)| *id != WidgetId::Seek),
    );
}

#[test]
fn nearest_interactive_reconciles_hidden_focused_control() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 120.0,
        has_playlist: true,
        cast_available: true,
        chapter_name: Some("Opening".into()),
        ..BarView::default()
    });
    assert_eq!(
        bar.nearest_interactive(WidgetId::Chapter),
        Some(WidgetId::Chapter)
    );

    // Shrink bar so Chapter hides; nearest interactive control moves to Time beside it.
    bar.set_width(540.0);
    assert!(!bar.widget(WidgetId::Chapter).unwrap().visible);
    assert_eq!(
        bar.nearest_interactive(WidgetId::Chapter),
        Some(WidgetId::Time)
    );
}

#[test]
fn bar_formats_times_like_youtube_without_leading_zero_on_largest_unit() {
    let mut bar = BottomBar::new();
    bar.apply_view(&BarView {
        has_media: true,
        position: 7.0,
        duration: 50.0,
        ..BarView::default()
    });
    assert!(matches!(
        &bar.widget(WidgetId::Time).unwrap().kind,
        Kind::Label { text, .. } if text == "0:07 / 0:50"
    ));

    bar.apply_view(&BarView {
        has_media: true,
        position: 724.0,
        duration: 5025.0,
        ..BarView::default()
    });
    assert!(matches!(
        &bar.widget(WidgetId::Time).unwrap().kind,
        Kind::Label { text, .. } if text == "12:04 / 1:23:45"
    ));

    bar.apply_view(&BarView {
        has_media: true,
        position: 724.0,
        duration: 7707.0,
        show_remaining: true,
        ..BarView::default()
    });
    assert!(matches!(
        &bar.widget(WidgetId::Time).unwrap().kind,
        Kind::Label { text, .. } if text == "\u{2212}1:56:23 / 2:08:27"
    ));
}
