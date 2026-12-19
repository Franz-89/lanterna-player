use super::*;

#[test]
fn the_cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
    let mut bar = Bar::new();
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
    let mut bar = Bar::new();
    bar.set_width(600.0);
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    bar.set_width(900.0);
    assert!(bar.widget(WidgetId::Volume).unwrap().visible);
}

#[test]
fn pip_bar_shows_only_restore_play_and_close() {
    let mut bar = Bar::new();
    bar.set_width(240.0);
    bar.set_pip(true);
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
    // Back to the full bar: the compact buttons go and the rest returns.
    bar.set_pip(false);
    assert!(!bar.widget(WidgetId::Restore).unwrap().visible);
    assert!(bar.widget(WidgetId::Fullscreen).unwrap().visible);
}

#[test]
fn ab_repeat_sets_points_then_clears() {
    let a = AbLoop::Off.advance(83.0);
    assert_eq!(a, AbLoop::Point(83.0));
    assert_eq!(a.range(), None);
    let active = a.advance(130.0);
    assert_eq!(active.range(), Some((83.0, 130.0)));
    assert_eq!(active.advance(90.0), AbLoop::Off);
}

#[test]
fn ab_repeat_accepts_reverse_points_and_ignores_empty_ranges() {
    let a = AbLoop::Point(9.0);
    assert_eq!(a.advance(4.0), AbLoop::Range(4.0, 9.0));
    assert_eq!(a.advance(9.0), a);
    assert_eq!(a.advance(f64::NAN), a);
    assert_eq!(AbLoop::Off.advance(-1.0), AbLoop::Off);
}

#[test]
fn ab_menu_label_follows_the_next_press() {
    use crate::strings::Key;
    assert_eq!(AbLoop::Off.menu_key(), Key::MenuRepeatAb);
    assert_eq!(AbLoop::Point(1.0).menu_key(), Key::MenuSetPointB);
    assert_eq!(AbLoop::Range(1.0, 2.0).menu_key(), Key::MenuClearAb);
}

#[test]
fn seek_track_shows_the_pending_marker_and_the_completed_range() {
    let mut bar = Bar::new();
    let mut view = BarView {
        duration: 100.0,
        has_media: true,
        ab_loop: AbLoop::Point(25.0),
        ..BarView::default()
    };
    let points = |b: &Bar| {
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

#[test]
fn view_drives_widgets_and_reports_changes() {
    let mut bar = Bar::new();
    let mut v = BarView {
        has_media: true,
        position: 30.0,
        duration: 120.0,
        buffered: 60.0,
        paused: false,
        volume: 100.0,
        has_next: true,
        chapters: vec![0.0, 60.0],
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(!bar.apply_view(&v), "the same view changes nothing");
    let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
    assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
    assert_eq!(seek.ticks, vec![0.0, 0.5]);
    assert!(!bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
    assert_eq!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::Icon(Icon::Pause)
    );
    v.paused = true;
    v.show_remaining = true;
    assert!(bar.apply_view(&v));
    assert_eq!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::Icon(Icon::Play)
    );
    match &bar.widget(WidgetId::Total).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "\u{2212}01:30"),
        k => panic!("unexpected {k:?}"),
    }
    v.muted = true;
    bar.apply_view(&v);
    assert_eq!(
        bar.widget(WidgetId::Mute).unwrap().kind,
        Kind::Icon(Icon::Mute)
    );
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
fn hit_testing_picks_enabled_interactive_widgets_only() {
    let mut bar = Bar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 100.0,
        has_next: true,
        ..BarView::default()
    });
    let play = bar.widget(WidgetId::PlayPause).unwrap().rect;
    let (px, py) = play.center();
    assert_eq!(bar.hit(px, py), Some(WidgetId::PlayPause));
    let prev = bar.widget(WidgetId::Previous).unwrap().rect;
    assert_eq!(
        bar.hit(prev.center().0, prev.center().1),
        None,
        "previous is disabled"
    );
    let elapsed = bar.widget(WidgetId::Elapsed).unwrap().rect;
    assert_eq!(
        bar.hit(elapsed.center().0, elapsed.center().1),
        None,
        "the elapsed label is inert"
    );
    let total = bar.widget(WidgetId::Total).unwrap().rect;
    assert_eq!(
        bar.hit(total.center().0, total.center().1),
        Some(WidgetId::Total)
    );
}

#[test]
fn no_duration_disables_seeking() {
    let mut bar = Bar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 0.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
    let r = bar.widget(WidgetId::Seek).unwrap().rect;
    assert_eq!(bar.hit(r.center().0, r.center().1), None);
}

#[test]
fn audio_bar_shows_the_player_controls_only() {
    let mut bar = Bar::new();
    bar.set_audio(true);
    bar.set_width(264.0);
    for id in [
        WidgetId::Previous,
        WidgetId::PlayPause,
        WidgetId::Next,
        WidgetId::Elapsed,
        WidgetId::Seek,
        WidgetId::Total,
        WidgetId::Mute,
        WidgetId::Volume,
    ] {
        assert!(bar.widget(id).unwrap().visible, "{id:?}");
    }
    for id in [
        WidgetId::Subtitles,
        WidgetId::Fullscreen,
        WidgetId::Restore,
        WidgetId::Close,
    ] {
        assert!(!bar.widget(id).unwrap().visible, "{id:?}");
    }
    bar.set_audio(false);
    bar.set_width(900.0);
    assert!(bar.widget(WidgetId::Fullscreen).unwrap().visible);
}
