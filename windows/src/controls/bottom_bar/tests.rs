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
fn single_row_layout_places_controls_left_to_right_with_seek_in_center_and_never_overlaps() {
    let full = compute_layout_params(&LayoutParams {
        width: theme::BAR_MAX_W,
        pip_allowed: true,
        cast: true,
        volume_expand_t: 1.0,
        ..LayoutParams::default()
    });
    let mut ordered = full.clone();
    ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
    let ids: Vec<_> = ordered.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        vec![
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
            WidgetId::Volume,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
            WidgetId::Subtitles,
            WidgetId::Settings,
            WidgetId::Pip,
            WidgetId::Cast,
            WidgetId::Fullscreen,
        ]
    );

    let prev = rect_of(&full, WidgetId::Previous).unwrap();
    let play = rect_of(&full, WidgetId::PlayPause).unwrap();
    let next = rect_of(&full, WidgetId::Next).unwrap();
    assert_eq!((prev.w, prev.h), (36.0, 36.0));
    assert_eq!((play.w, play.h), (40.0, 40.0));
    assert_eq!((next.w, next.h), (36.0, 36.0));
    assert!((play.x - prev.right() - theme::BAR_BUTTON_GAP).abs() < 0.01);
    assert!((next.x - play.right() - theme::BAR_BUTTON_GAP).abs() < 0.01);

    let min_window_bar = bar_width(theme::MIN_CLIENT_W as f32, BarMode::Timeline);
    for width in [
        960.0f32,
        800.0,
        640.0,
        560.0,
        min_window_bar,
        theme::BAR_FULL_MIN_W,
    ] {
        for expand in [0.0f32, 1.0] {
            let l = compute_layout_params(&LayoutParams {
                width,
                pip_allowed: true,
                cast: true,
                volume_expand_t: expand,
                ..LayoutParams::default()
            });
            let seek = rect_of(&l, WidgetId::Seek).unwrap();
            assert!(
                seek.w >= theme::SEEK_MIN_W - 0.01,
                "seek shrunk to {} at width {width}",
                seek.w
            );
            for (id, r) in &l {
                assert!(
                    r.y >= 0.0 && r.bottom() <= theme::BAR_H + 0.01,
                    "{id:?} exceeds single-row height at width {width}"
                );
            }
            assert_row_fits(width, l.iter());
        }
    }
}

#[test]
fn narrow_bar_hides_in_exact_order_and_keeps_core_controls() {
    // At wide width with all options enabled: Pip, Cast, Total, Previous/Next, Elapsed all fit.
    let full = compute_layout_params(&LayoutParams {
        width: 960.0,
        pip_allowed: true,
        cast: true,
        ..LayoutParams::default()
    });
    for id in [
        WidgetId::Pip,
        WidgetId::Cast,
        WidgetId::Total,
        WidgetId::Previous,
        WidgetId::Next,
        WidgetId::Elapsed,
    ] {
        assert!(rect_of(&full, id).is_some(), "{id:?} should fit at 960");
    }

    // Walk down from 960 to BAR_FULL_MIN_W and verify hiding order:
    // 1. Pip, 2. Cast, 3. Total, 4. Previous+Next (together), 5. Elapsed;
    // PlayPause, Mute, Seek (>= 96), Subtitles, Settings, Fullscreen stay.
    let mut dropped_order: Vec<WidgetId> = Vec::new();
    let watched = [
        WidgetId::Pip,
        WidgetId::Cast,
        WidgetId::Total,
        WidgetId::Previous,
        WidgetId::Elapsed,
    ];
    for w in (theme::BAR_FULL_MIN_W as i32..=960).rev() {
        let width = w as f32;
        for expand in [0.0f32, 1.0] {
            let l = compute_layout_params(&LayoutParams {
                width,
                pip_allowed: true,
                cast: true,
                volume_expand_t: expand,
                ..LayoutParams::default()
            });
            assert_row_fits(width, l.iter());
            assert_eq!(
                rect_of(&l, WidgetId::Previous).is_some(),
                rect_of(&l, WidgetId::Next).is_some(),
                "Previous and Next must hide together at width {width}"
            );
            let seek = rect_of(&l, WidgetId::Seek).unwrap();
            assert!(
                seek.w >= theme::SEEK_MIN_W - 0.01,
                "seek below min at width {width}"
            );
            for must_stay in [
                WidgetId::PlayPause,
                WidgetId::Mute,
                WidgetId::Seek,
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
fn audio_controls_fit_at_minimum_and_wide_widths_without_video_buttons() {
    let audio_bar_width =
        |w: u32| crate::audio_mode::layout::bar_width(w as f32, theme::AUDIO_CLIENT_H as f32);
    let min_bar_w = audio_bar_width(theme::AUDIO_WINDOW_MIN_W);
    let default_bar_w = audio_bar_width(theme::AUDIO_WINDOW_DEFAULT_W);
    for width in [min_bar_w, default_bar_w, 460.0] {
        let layout = compute_layout_params(&LayoutParams {
            width,
            mode: BarMode::Compact,
            pip_allowed: false,
            cast: true,
            volume_expand_t: 1.0,
            ..LayoutParams::default()
        });
        assert_eq!(rect_of(&layout, WidgetId::Volume).unwrap().w, 48.0);
        for omitted in [
            WidgetId::Subtitles,
            WidgetId::Settings,
            WidgetId::Pip,
            WidgetId::Fullscreen,
        ] {
            assert!(rect_of(&layout, omitted).is_none(), "{omitted:?} in audio");
        }
        let seek = rect_of(&layout, WidgetId::Seek).unwrap();
        assert!(seek.w >= theme::SEEK_MIN_W - 0.01);
        assert!(rect_of(&layout, WidgetId::PlayPause).is_some());
        assert!(rect_of(&layout, WidgetId::Mute).is_some());
        assert_row_fits(width, layout.iter());
        for (_, r) in &layout {
            assert!(r.y >= 0.0 && r.bottom() <= theme::AUDIO_BAR_H + 0.01);
        }
    }

    // The default audio window shows the full audio row in left-to-right order.
    let mut wide = compute_layout_params(&LayoutParams {
        width: default_bar_w,
        mode: BarMode::Compact,
        pip_allowed: false,
        cast: true,
        volume_expand_t: 1.0,
        ..LayoutParams::default()
    });
    wide.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
    let wide_ids: Vec<_> = wide.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        wide_ids,
        vec![
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
            WidgetId::Volume,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
            WidgetId::Cast,
        ]
    );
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
fn previous_and_next_always_shown_and_reflect_enablement() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 120.0,
        has_previous: false,
        has_next: false,
        ..BarView::default()
    };
    bar.apply_view(&v);
    let prev = bar.widget(WidgetId::Previous).unwrap();
    let next = bar.widget(WidgetId::Next).unwrap();
    let play = bar.widget(WidgetId::PlayPause).unwrap();
    assert!(prev.visible && !prev.enabled);
    assert!(next.visible && !next.enabled);
    assert!(matches!(
        prev.kind,
        Kind::IconButton {
            icon: Icon::SkipPrevious,
            size,
        } if size == theme::PANEL_ICON_SIZE
    ));
    assert!(matches!(
        play.kind,
        Kind::IconButton {
            size,
            ..
        } if size == theme::BAR_ICON_SIZE
    ));

    v.has_previous = true;
    v.has_next = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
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
    let elapsed_x_collapsed = bar.widget(WidgetId::Elapsed).unwrap().rect.x;
    assert!(bar.set_volume_expand(1.0));
    assert!(bar.widget(WidgetId::Volume).unwrap().visible);
    let elapsed_x_expanded = bar.widget(WidgetId::Elapsed).unwrap().rect.x;
    assert!(elapsed_x_expanded > elapsed_x_collapsed);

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
    assert_eq!(bar_width(2000.0, BarMode::Timeline), 960.0);
    assert_eq!(bar_width(500.0, BarMode::Timeline), 468.0);
    assert_eq!(bar_width(10.0, BarMode::Timeline), 0.0);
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
        has_previous: true,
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
    assert!(bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::IconButton {
            icon: Icon::Pause,
            ..
        }
    ));
    match &bar.widget(WidgetId::Elapsed).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "0:30"),
        k => panic!("unexpected {k:?}"),
    }
    match &bar.widget(WidgetId::Total).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "2:00"),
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
    match &bar.widget(WidgetId::Total).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "\u{2212}1:30"),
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
        has_previous: true,
        has_next: true,
        has_subtitles: true,
        cast_available: true,
        ..BarView::default()
    });
    assert_eq!(
        bar.focus_order(),
        vec![
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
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
    bar.set_mode(BarMode::Timeline);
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
    assert!(!bar.widget(WidgetId::Elapsed).unwrap().clickable);
    assert!(!bar.widget(WidgetId::Total).unwrap().clickable);
    assert_eq!(bar.hit(300.0, 30.0), None);
}

#[test]
fn expanded_volume_slider_always_gets_full_width_when_speaker_hovers() {
    for width in [448.0, theme::BAR_FULL_MIN_W] {
        let l = compute_layout_params(&LayoutParams {
            width,
            pip_allowed: true,
            cast: true,
            volume_expand_t: 1.0,
            ..LayoutParams::default()
        });
        let vol = rect_of(&l, WidgetId::Volume).expect("slider gets room");
        let seek = rect_of(&l, WidgetId::Seek).expect("seek stays");
        assert!((vol.w - theme::BAR_VOLUME_W).abs() < 0.01);
        assert!(seek.w >= theme::SEEK_MIN_W - 0.01);
        assert_row_fits(width, l.iter());
    }
}

#[test]
fn nearest_interactive_reconciles_hidden_focused_control() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 120.0,
        has_previous: true,
        has_next: true,
        cast_available: true,
        ..BarView::default()
    });
    assert_eq!(bar.nearest_interactive(WidgetId::Pip), Some(WidgetId::Pip));

    // Shrink bar so Pip hides; nearest interactive control moves to Settings beside it.
    bar.set_width(500.0);
    assert!(!bar.widget(WidgetId::Pip).unwrap().visible);
    assert_eq!(
        bar.nearest_interactive(WidgetId::Pip),
        Some(WidgetId::Settings)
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
        &bar.widget(WidgetId::Elapsed).unwrap().kind,
        Kind::Label { text, .. } if text == "0:07"
    ));
    assert!(matches!(
        &bar.widget(WidgetId::Total).unwrap().kind,
        Kind::Label { text, .. } if text == "0:50"
    ));

    bar.apply_view(&BarView {
        has_media: true,
        position: 724.0,
        duration: 5025.0,
        ..BarView::default()
    });
    assert!(matches!(
        &bar.widget(WidgetId::Elapsed).unwrap().kind,
        Kind::Label { text, .. } if text == "12:04"
    ));
    assert!(matches!(
        &bar.widget(WidgetId::Total).unwrap().kind,
        Kind::Label { text, .. } if text == "1:23:45"
    ));

    bar.apply_view(&BarView {
        has_media: true,
        position: 724.0,
        duration: 7707.0,
        show_remaining: true,
        ..BarView::default()
    });
    assert!(matches!(
        &bar.widget(WidgetId::Elapsed).unwrap().kind,
        Kind::Label { text, .. } if text == "12:04"
    ));
    assert!(matches!(
        &bar.widget(WidgetId::Total).unwrap().kind,
        Kind::Label { text, .. } if text == "\u{2212}1:56:23"
    ));
}

#[test]
fn seek_knob_clears_neighbours_and_pill_edges_at_both_extremes() {
    let audio_min = crate::audio_mode::layout::bar_width(
        theme::AUDIO_WINDOW_MIN_W as f32,
        theme::AUDIO_CLIENT_H as f32,
    );
    for (mode, min, pad) in [
        (BarMode::Timeline, theme::BAR_FULL_MIN_W, theme::BAR_PAD),
        (BarMode::Compact, audio_min, 6.0),
    ] {
        for width in min as u32..=theme::BAR_MAX_W as u32 {
            for expand in [0.0, 0.1, 0.5, 1.0] {
                let mut layout = compute_layout_params(&LayoutParams {
                    mode,
                    width: width as f32,
                    cast: true,
                    volume_expand_t: expand,
                    ..LayoutParams::default()
                });
                layout.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
                let i = layout
                    .iter()
                    .position(|(id, _)| *id == WidgetId::Seek)
                    .unwrap();
                let seek = layout[i].1;
                let before = layout[i - 1].1.right();
                let after = layout.get(i + 1).map_or(width as f32, |(_, rect)| rect.x);
                assert!(seek.x - theme::BAR_KNOB_HOVER_R >= before + pad - 0.01);
                assert!(seek.right() + theme::BAR_KNOB_HOVER_R <= after - pad + 0.01);
                assert!(seek.w >= theme::SEEK_MIN_W - 0.01);
            }
        }
    }
}

#[test]
fn padded_seek_hit_cannot_take_a_visible_neighbours_click() {
    let mut bar = BottomBar::new();
    let make_interactive = |bar: &mut BottomBar, id, rect| {
        let w = bar.widget_mut(id).unwrap();
        w.rect = rect;
        w.visible = true;
        w.enabled = true;
    };
    for neighbour in [WidgetId::Mute, WidgetId::Volume] {
        bar.widgets.iter_mut().for_each(|w| w.visible = false);
        make_interactive(&mut bar, neighbour, Rect::new(0.0, 20.0, 30.0, 4.0));
        make_interactive(&mut bar, WidgetId::Seek, Rect::new(34.0, 20.0, 96.0, 4.0));
        assert_eq!(bar.hit(29.0, 22.0), Some(neighbour));
        bar.widget_mut(neighbour).unwrap().enabled = false;
        assert_eq!(bar.hit(29.0, 22.0), None);
        assert_eq!(bar.hit(42.0, 22.0), Some(WidgetId::Seek));
    }
}

#[test]
fn volume_track_round_trips_normal_and_boost_values() {
    for width in [48.0, 64.0] {
        let track = VolumeTrack::new(width);
        assert!(((track.boost_start - track.normal_end) * width - theme::CHAPTER_GAP).abs() < 1e-5);
        for value in [0.0, 50.0, 100.0, 115.0, VOLUME_MAX] {
            let knob = track.knob((value / VOLUME_MAX) as f32);
            assert_eq!(track.volume(knob, false), value);
            if value > 100.0 {
                assert!(knob > track.boost_start);
            }
        }
        assert_eq!(track.volume(1.0, true), VOLUME_MAX);
        assert_eq!(track.knob(1.0), 1.0);
    }
}

#[test]
fn volume_gap_and_drag_snap_land_at_unity() {
    let track = VolumeTrack::new(64.0);
    for fraction in [
        track.normal_end,
        track.knob(NORMAL_FRACTION),
        track.boost_start,
    ] {
        assert_eq!(track.volume(fraction, false), 100.0);
    }
    for value in [96.0, 98.0, 102.0, 104.0] {
        let knob = track.knob((value / VOLUME_MAX) as f32);
        assert_eq!(track.volume(knob, false), value);
        let expected = if (value - 100.0).abs() <= 3.0 {
            100.0
        } else {
            value
        };
        assert_eq!(track.volume(knob, true), expected);
    }
}

#[test]
fn volume_split_notch_appears_when_knob_covers_unity_gap() {
    let track = VolumeTrack::new(64.0);
    let rect = Rect::new(10.0, 28.0, 64.0, 4.0);
    let unity_x = rect.x + rect.w * track.knob(NORMAL_FRACTION);
    let notch = track
        .split_notch(rect, unity_x, 30.0, theme::BAR_KNOB_REST_R)
        .expect("notch shown at 100%");
    assert!((notch.w - theme::CHAPTER_GAP).abs() < 1e-5);
    assert!(notch.x < unity_x && notch.right() > unity_x);
    let zero_x = rect.x;
    assert!(
        track
            .split_notch(rect, zero_x, 30.0, theme::BAR_KNOB_REST_R)
            .is_none()
    );
}

#[test]
fn an_audio_file_has_no_pip_button() {
    let mut bar = BottomBar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    let pip = bar.widget(WidgetId::Pip).unwrap();
    assert!(pip.visible && pip.enabled);

    v.profile = MediaProfile::for_kind(lanterna_core::MediaKind::Audio);
    assert!(bar.apply_view(&v));
    let pip = bar.widget(WidgetId::Pip).unwrap();
    assert!(!pip.visible && !pip.enabled);
}

#[test]
fn image_bar_layout_follows_profile_for_still_short_and_long_animations() {
    use lanterna_core::{ImageDetails, ImageFormat, MediaKind};

    let still = MediaProfile::for_kind(MediaKind::Image);
    let short_anim = MediaProfile::for_parts(
        MediaKind::Image,
        0.0,
        Some(&ImageDetails {
            format: Some(ImageFormat::Gif),
            animated: true,
            frame_count: Some(5),
            loop_count: Some(0),
            converted: false,
            motion: false,
            hdr: false,
        }),
    );
    let long_anim = MediaProfile::for_parts(
        MediaKind::Image,
        15.0,
        Some(&ImageDetails {
            format: Some(ImageFormat::Gif),
            animated: true,
            frame_count: Some(150),
            loop_count: Some(0),
            converted: false,
            motion: false,
            hdr: false,
        }),
    );

    let ordered_ids = |bar: &BottomBar| -> Vec<WidgetId> {
        let mut ws: Vec<_> = bar.widgets.iter().filter(|w| w.visible).collect();
        ws.sort_by(|a, b| a.rect.x.partial_cmp(&b.rect.x).unwrap());
        ws.into_iter().map(|w| w.id).collect()
    };

    let mut bar = BottomBar::new();
    bar.set_mode(BarMode::Picture);
    bar.set_width(960.0);

    // Still image: compact centred width (smaller than 960), no PlayPause, no timeline.
    bar.apply_view(&BarView {
        has_media: true,
        profile: still,
        has_previous: true,
        has_next: true,
        can_slideshow: true,
        ..BarView::default()
    });
    assert!(
        bar.width < 400.0,
        "still bar should hug content: {}",
        bar.width
    );
    assert_eq!(
        ordered_ids(&bar),
        vec![
            WidgetId::Previous,
            WidgetId::Next,
            WidgetId::Zoom,
            WidgetId::Rotate,
            WidgetId::Slideshow,
            WidgetId::Info,
            WidgetId::Settings,
            WidgetId::Fullscreen,
        ]
    );

    // Short animation: adds PlayPause after Next, still compact without timeline.
    bar.apply_view(&BarView {
        has_media: true,
        profile: short_anim,
        has_previous: true,
        has_next: true,
        can_slideshow: true,
        ..BarView::default()
    });
    assert!(
        bar.width < 450.0,
        "short anim bar should hug content: {}",
        bar.width
    );
    assert_eq!(
        ordered_ids(&bar),
        vec![
            WidgetId::Previous,
            WidgetId::Next,
            WidgetId::PlayPause,
            WidgetId::Zoom,
            WidgetId::Rotate,
            WidgetId::Slideshow,
            WidgetId::Info,
            WidgetId::Settings,
            WidgetId::Fullscreen,
        ]
    );

    // Long animation: full bar width with Elapsed, Seek, Total in the middle.
    bar.apply_view(&BarView {
        has_media: true,
        profile: long_anim,
        duration: 15.0,
        has_previous: true,
        has_next: true,
        can_slideshow: true,
        ..BarView::default()
    });
    assert_eq!(bar.width, 960.0);
    assert_eq!(
        ordered_ids(&bar),
        vec![
            WidgetId::Previous,
            WidgetId::Next,
            WidgetId::PlayPause,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
            WidgetId::Zoom,
            WidgetId::Rotate,
            WidgetId::Slideshow,
            WidgetId::Info,
            WidgetId::Settings,
            WidgetId::Fullscreen,
        ]
    );

    // Zoom icon shows what clicking will do; Slideshow reflects active state.
    assert!(matches!(
        bar.widget(WidgetId::Zoom).unwrap().kind,
        Kind::IconButton {
            icon: Icon::ZoomIn,
            ..
        }
    ));
    assert!(!bar.widget(WidgetId::Slideshow).unwrap().active);
    bar.apply_view(&BarView {
        has_media: true,
        profile: still,
        image_zoomed: true,
        slideshow: true,
        can_slideshow: true,
        ..BarView::default()
    });
    assert!(matches!(
        bar.widget(WidgetId::Zoom).unwrap().kind,
        Kind::IconButton {
            icon: Icon::ZoomOut,
            ..
        }
    ));
    assert!(bar.widget(WidgetId::Slideshow).unwrap().active);
}

#[test]
fn narrow_image_bar_hides_in_exact_order_and_keeps_core_controls() {
    // Hiding order: Total, Elapsed, Info, Rotate, Zoom, Previous+Next (together);
    // never Slideshow, Settings, Fullscreen, PlayPause, Seek.
    let watched = [
        WidgetId::Total,
        WidgetId::Elapsed,
        WidgetId::Info,
        WidgetId::Rotate,
        WidgetId::Zoom,
        WidgetId::Previous,
    ];
    let mut dropped_order: Vec<WidgetId> = Vec::new();
    for w in (320..=960).rev() {
        let width = w as f32;
        let (bar_w, l) = compute_layout_with_width(&LayoutParams {
            width,
            mode: BarMode::Picture,
            play_pause: true,
            timeline: true,
            ..LayoutParams::default()
        });
        assert_eq!(bar_w, width);
        assert_row_fits(width, l.iter());
        assert_eq!(
            rect_of(&l, WidgetId::Previous).is_some(),
            rect_of(&l, WidgetId::Next).is_some(),
            "Previous and Next must hide together at width {width}"
        );
        let seek = rect_of(&l, WidgetId::Seek).unwrap();
        assert!(seek.w >= theme::SEEK_MIN_W - 0.01);
        for must_stay in [
            WidgetId::PlayPause,
            WidgetId::Seek,
            WidgetId::Slideshow,
            WidgetId::Settings,
            WidgetId::Fullscreen,
        ] {
            assert!(
                rect_of(&l, must_stay).is_some(),
                "{must_stay:?} dropped at width {width}"
            );
        }
        for &id in &watched {
            if rect_of(&l, id).is_none() && !dropped_order.contains(&id) {
                dropped_order.push(id);
            }
        }
    }
    assert_eq!(dropped_order, watched);

    // Without timeline: drops Info, Rotate, Zoom, Previous+Next in order and shrinks pill width to fit.
    let mut still_dropped: Vec<WidgetId> = Vec::new();
    let still_watched = [
        WidgetId::Info,
        WidgetId::Rotate,
        WidgetId::Zoom,
        WidgetId::Previous,
    ];
    for w in (140..=360).rev() {
        let width = w as f32;
        let (bar_w, l) = compute_layout_with_width(&LayoutParams {
            width,
            mode: BarMode::Picture,
            play_pause: false,
            timeline: false,
            ..LayoutParams::default()
        });
        assert!(bar_w <= width + 0.01);
        assert_row_fits(bar_w, l.iter());
        for must_stay in [
            WidgetId::Slideshow,
            WidgetId::Settings,
            WidgetId::Fullscreen,
        ] {
            assert!(
                rect_of(&l, must_stay).is_some(),
                "{must_stay:?} dropped at width {width}"
            );
        }
        for &id in &still_watched {
            if rect_of(&l, id).is_none() && !still_dropped.contains(&id) {
                still_dropped.push(id);
            }
        }
    }
    assert_eq!(still_dropped, still_watched);
}

#[test]
fn info_button_sits_between_slideshow_and_settings_and_is_lit_while_its_panel_is_open() {
    use lanterna_core::MediaKind;

    let mut bar = BottomBar::new();
    bar.set_mode(BarMode::Picture);
    bar.set_width(960.0);
    let mut view = BarView {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        ..BarView::default()
    };
    bar.apply_view(&view);
    let info = bar.widget(WidgetId::Info).unwrap();
    assert!(info.visible && info.enabled && !info.active);
    assert!(matches!(
        info.kind,
        Kind::IconButton {
            icon: Icon::Info,
            ..
        }
    ));
    let x = |id| bar.widget(id).unwrap().rect.x;
    assert!(x(WidgetId::Slideshow) < x(WidgetId::Info));
    assert!(x(WidgetId::Info) < x(WidgetId::Settings));

    view.image_info_open = true;
    bar.apply_view(&view);
    assert!(bar.widget(WidgetId::Info).unwrap().active);

    // A video has no information button, and it would be disabled there anyway.
    bar.set_mode(BarMode::Timeline);
    view.profile = MediaProfile::for_kind(MediaKind::Video);
    bar.apply_view(&view);
    let info = bar.widget(WidgetId::Info).unwrap();
    assert!(!info.visible && !info.enabled);
}

#[test]
fn motion_button_shows_only_with_a_clip_before_slideshow_and_is_lit_while_it_plays() {
    use lanterna_core::MediaKind;

    let mut bar = BottomBar::new();
    bar.set_mode(BarMode::Picture);
    bar.set_width(960.0);
    let mut view = BarView {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        ..BarView::default()
    };
    bar.apply_view(&view);
    assert!(!bar.widget(WidgetId::Motion).unwrap().visible);
    let without = bar.width;

    view.can_motion = true;
    bar.apply_view(&view);
    let motion = bar.widget(WidgetId::Motion).unwrap();
    assert!(motion.visible && motion.enabled && !motion.active);
    assert!(matches!(
        motion.kind,
        Kind::IconButton {
            icon: Icon::MotionPhotosOn,
            ..
        }
    ));
    let x = |id| bar.widget(id).unwrap().rect.x;
    assert!(x(WidgetId::Motion) < x(WidgetId::Slideshow));
    assert!(x(WidgetId::Rotate) < x(WidgetId::Motion));
    // A still picture has no timeline, so the bar is as wide as its content.
    assert!(bar.width > without);

    view.motion = true;
    bar.apply_view(&view);
    assert!(bar.widget(WidgetId::Motion).unwrap().active);
}

#[test]
fn narrow_image_bar_drops_the_motion_button_after_info_and_before_rotate() {
    let watched = [
        WidgetId::Total,
        WidgetId::Elapsed,
        WidgetId::Info,
        WidgetId::Motion,
        WidgetId::Rotate,
        WidgetId::Zoom,
        WidgetId::Previous,
    ];
    let mut dropped: Vec<WidgetId> = Vec::new();
    for w in (320..=960).rev() {
        let width = w as f32;
        let (_, l) = compute_layout_with_width(&LayoutParams {
            width,
            mode: BarMode::Picture,
            motion: true,
            ..LayoutParams::default()
        });
        assert_row_fits(width, l.iter());
        assert!(rect_of(&l, WidgetId::Slideshow).is_some());
        for &id in &watched {
            if rect_of(&l, id).is_none() && !dropped.contains(&id) {
                dropped.push(id);
            }
        }
    }
    assert_eq!(dropped, watched);
}

#[test]
fn the_bar_mode_follows_the_bar_set_of_the_profile() {
    use lanterna_core::MediaProfile;
    use lanterna_core::media::formats::MediaKind;
    use lanterna_core::media::profile::BarSet;

    assert_eq!(BarMode::of(BarSet::Timeline, false), BarMode::Timeline);
    assert_eq!(BarMode::of(BarSet::Timeline, true), BarMode::Timeline);
    assert_eq!(BarMode::of(BarSet::Compact, true), BarMode::Compact);
    // The compact set shows the full bar while the compact window is not at its compact size.
    assert_eq!(BarMode::of(BarSet::Compact, false), BarMode::Timeline);
    assert_eq!(BarMode::of(BarSet::Picture, false), BarMode::Picture);
    assert_eq!(BarMode::of(BarSet::Picture, true), BarMode::Picture);

    let mode = |kind| BarMode::of(MediaProfile::for_kind(kind).bar, true);
    assert_eq!(mode(MediaKind::Video), BarMode::Timeline);
    assert_eq!(mode(MediaKind::Audio), BarMode::Compact);
    assert_eq!(mode(MediaKind::Image), BarMode::Picture);
    assert_eq!(mode(MediaKind::Model), BarMode::Model);
    assert_eq!(BarMode::of(BarSet::Model, false), BarMode::Model);
}

#[test]
fn the_model_bar_is_as_wide_as_its_content_and_lists_the_buttons_in_order() {
    let (bar_w, l) = compute_layout_with_width(&LayoutParams {
        width: 900.0,
        mode: BarMode::Model,
        play_pause: false,
        timeline: false,
        ..LayoutParams::default()
    });
    let ids: Vec<WidgetId> = l.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        [
            WidgetId::Previous,
            WidgetId::Next,
            WidgetId::ResetView,
            WidgetId::Turntable,
            WidgetId::Wireframe,
            WidgetId::Info,
            WidgetId::Fullscreen,
        ]
    );
    // Content only: the bar is not stretched to the room it was given.
    assert!(bar_w < 450.0, "{bar_w}");
    assert_row_fits(bar_w, l.iter());
    let xs: Vec<f32> = l.iter().map(|(_, r)| r.x).collect();
    assert!(xs.windows(2).all(|p| p[0] < p[1]), "{xs:?}");
}

#[test]
fn a_narrow_model_bar_hides_info_wireframe_turntable_reset_then_previous_and_next() {
    let watched = [
        WidgetId::Info,
        WidgetId::Wireframe,
        WidgetId::Turntable,
        WidgetId::ResetView,
        WidgetId::Previous,
    ];
    let mut dropped_order: Vec<WidgetId> = Vec::new();
    for w in (60..=400).rev() {
        let width = w as f32;
        let (bar_w, l) = compute_layout_with_width(&LayoutParams {
            width,
            mode: BarMode::Model,
            play_pause: false,
            timeline: false,
            ..LayoutParams::default()
        });
        assert!(bar_w <= width + 0.01, "{bar_w} > {width}");
        assert_eq!(
            rect_of(&l, WidgetId::Previous).is_some(),
            rect_of(&l, WidgetId::Next).is_some(),
            "Previous and Next hide together at width {width}"
        );
        assert!(
            rect_of(&l, WidgetId::Fullscreen).is_some(),
            "Fullscreen dropped at width {width}"
        );
        for &id in &watched {
            if rect_of(&l, id).is_none() && !dropped_order.contains(&id) {
                dropped_order.push(id);
            }
        }
    }
    assert_eq!(dropped_order, watched);
}

#[test]
fn the_model_toggles_look_on_when_the_model_says_so() {
    let mut bar = BottomBar::new();
    bar.set_mode(BarMode::Model);
    bar.apply_view(&BarView {
        has_media: true,
        model_wireframe: true,
        model_turntable: false,
        ..BarView::default()
    });
    assert!(bar.widget(WidgetId::Wireframe).unwrap().active);
    assert!(!bar.widget(WidgetId::Turntable).unwrap().active);
    assert!(bar.widget(WidgetId::ResetView).unwrap().enabled);
}
