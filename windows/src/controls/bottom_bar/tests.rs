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

/// The widgets, left to right, do not overlap and stay within a bar of `width`.
fn assert_fits<'a>(width: f32, rects: impl Iterator<Item = &'a (WidgetId, Rect)>) {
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
fn audio_controls_fit_at_minimum_width() {
    let cover = theme::AUDIO_CLIENT_H as f32 - 2.0 * theme::AUDIO_PAD;
    let width = theme::AUDIO_MIN_W as f32 - cover - 3.0 * theme::AUDIO_PAD;
    let layout = compute_layout(width, BarMode::Audio);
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
fn layout_fits_and_does_not_overlap() {
    for width in [960.0f32, 800.0, 640.0, 560.0, 448.0] {
        let l = compute_layout(width, BarMode::Full);
        assert_fits(width, l.iter().filter(|(id, _)| *id != WidgetId::Seek));
        let seek = rect_of(&l, WidgetId::Seek).unwrap();
        assert!(seek.w >= 20.0 && seek.right() <= rect_of(&l, WidgetId::Total).unwrap().x);
    }
}

#[test]
fn narrow_bar_sheds_elements_without_overlap() {
    for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
        let width = width as f32;
        let l = compute_layout(width, BarMode::Full);
        assert_fits(width, l.iter());
        assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0);
        for id in [
            WidgetId::PlayPause,
            WidgetId::Subtitles,
            WidgetId::Fullscreen,
        ] {
            assert!(rect_of(&l, id).is_some(), "{id:?} dropped at width {width}");
        }
    }
}

#[test]
fn the_cast_button_sits_left_of_subtitles_without_overlap_or_squeezing_the_seek_bar() {
    for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
        let width = width as f32;
        let l = compute_layout_with(width, BarMode::Full, true);
        assert_fits(width, l.iter());
        assert!(
            rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0,
            "seek bar too short at width {width}"
        );
        if let Some(cast) = rect_of(&l, WidgetId::Cast) {
            let subtitles = rect_of(&l, WidgetId::Subtitles).unwrap();
            assert!(cast.right() <= subtitles.x);
            assert_eq!(cast.y, subtitles.y);
        }
    }
    assert!(
        rect_of(
            &compute_layout_with(900.0, BarMode::Full, true),
            WidgetId::Cast
        )
        .is_some()
    );
    assert!(
        rect_of(
            &compute_layout_with(900.0, BarMode::Full, false),
            WidgetId::Cast
        )
        .is_none()
    );
    assert!(
        rect_of(
            &compute_layout_with(300.0, BarMode::Full, true),
            WidgetId::Cast
        )
        .is_none(),
        "dropped when narrow"
    );
    assert!(
        rect_of(
            &compute_layout_with(184.0, BarMode::Pip, true),
            WidgetId::Cast
        )
        .is_none()
    );
    assert!(
        rect_of(
            &compute_layout_with(500.0, BarMode::Audio, true),
            WidgetId::Cast
        )
        .is_none()
    );
}

#[test]
fn the_cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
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
    bar.set_width(840.0);
    assert!(
        bar.widget(WidgetId::Cast).unwrap().visible,
        "a resize keeps it"
    );
    v.cast_available = false;
    v.casting = false;
    assert!(bar.apply_view(&v));
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.focus_order().contains(&WidgetId::Cast));
}

#[test]
fn compact_bar_drops_the_volume_slider() {
    assert!(rect_of(&compute_layout(900.0, BarMode::Full), WidgetId::Volume).is_some());
    assert!(rect_of(&compute_layout(600.0, BarMode::Full), WidgetId::Volume).is_none());
    let mut bar = BottomBar::new();
    bar.set_width(600.0);
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    bar.set_width(900.0);
    assert!(bar.widget(WidgetId::Volume).unwrap().visible);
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
        has_previous: false,
        has_next: true,
        chapters: vec![0.0, 60.0],
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(!bar.apply_view(&v), "same view changes nothing");
    let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
    assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
    assert_eq!(seek.ticks, vec![0.0, 0.5]);
    assert!(!bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::IconButton {
            glyph: glyph::PAUSE,
            ..
        }
    ));
    v.paused = true;
    v.show_remaining = true;
    assert!(bar.apply_view(&v));
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::IconButton {
            glyph: glyph::PLAY,
            ..
        }
    ));
    match &bar.widget(WidgetId::Total).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "\u{2212}01:30"),
        k => panic!("unexpected {k:?}"),
    }
    v.muted = true;
    bar.apply_view(&v);
    assert!(matches!(
        bar.widget(WidgetId::Mute).unwrap().kind,
        Kind::IconButton {
            glyph: glyph::MUTE,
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
fn no_duration_disables_seeking() {
    let mut bar = BottomBar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 0.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
    assert_eq!(bar.hit(300.0, 28.0), None);
}
