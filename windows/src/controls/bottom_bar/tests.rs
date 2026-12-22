use super::*;

/// A playing video of `duration` seconds.
fn view(duration: f64) -> BarView {
    BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: duration > 0.0,
            ..BarFacts::default()
        },
        duration,
        volume: 100.0,
        ..BarView::default()
    }
}

fn icon_of(bar: &BottomBar, id: WidgetId) -> (Icon, f32) {
    match bar.widget(id).unwrap().kind {
        Kind::IconButton { icon, size } => (icon, size),
        ref other => panic!("{id:?} is {other:?}"),
    }
}

fn text_of_label(bar: &BottomBar, id: WidgetId) -> &str {
    match &bar.widget(id).unwrap().kind {
        Kind::Label { text, .. } => text,
        other => panic!("{id:?} is {other:?}"),
    }
}

#[test]
fn seek_track_shows_the_pending_marker_and_the_completed_range() {
    let mut bar = BottomBar::new();
    let mut view = BarView {
        ab_loop: AbLoop::Point(25.0),
        ..view(100.0)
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

#[test]
fn cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
    let mut bar = BottomBar::new();
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible, "no TV known");
    let mut v = view(60.0);
    v.facts.cast_available = true;
    assert!(bar.apply_view(&v));
    let cast = bar.widget(WidgetId::Cast).unwrap();
    assert!(cast.visible && !cast.active);
    v.facts.casting = true;
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().active);
    assert_eq!(icon_of(&bar, WidgetId::Cast).0, Icon::CastConnected);
    v.facts.cast_available = false;
    v.facts.casting = false;
    assert!(bar.apply_view(&v));
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.focus_order().contains(&WidgetId::Cast));
}

#[test]
fn volume_slider_collapses_until_expanded_and_a11y_keeps_it() {
    let mut bar = BottomBar::new();
    bar.apply_view(&view(60.0));
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    assert!(bar.a11y_order().contains(&WidgetId::Volume));
    assert!(bar.set_volume_expand(1.0));
    assert!(bar.widget(WidgetId::Volume).unwrap().visible);

    // Near-zero tolerance never drops the exact collapsed (or expanded) endpoint.
    assert!(!bar.set_volume_expand(1.0));
    assert!(bar.set_volume_expand(5e-5));
    assert!(bar.set_volume_expand(0.0));
    assert_eq!(bar.volume_expand_t(), 0.0);
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    assert!(bar.set_volume_expand(1.0 - 5e-5));
    assert!(bar.set_volume_expand(1.0));
    assert_eq!(bar.volume_expand_t(), 1.0);
}

#[test]
fn view_drives_widgets_and_reports_changes() {
    let mut bar = BottomBar::new();
    let mut v = BarView {
        position: 30.0,
        buffered: 60.0,
        chapters: vec![0.0, 60.0],
        ..view(120.0)
    };
    v.facts.has_previous = true;
    v.facts.has_subtitles = true;
    v.facts.subtitles_on = true;
    assert!(bar.apply_view(&v));
    assert!(!bar.apply_view(&v), "same view changes nothing");
    let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
    assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
    assert_eq!(seek.ticks, vec![0.0, 0.5]);
    assert!(bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(!bar.widget(WidgetId::Next).unwrap().enabled);
    assert!(bar.widget(WidgetId::Subtitles).unwrap().active);
    let play = |bar: &BottomBar| icon_of(bar, WidgetId::PlayPause).0;
    assert_eq!(play(&bar), Icon::Pause);
    assert_eq!(text_of_label(&bar, WidgetId::Elapsed), "0:30");
    assert_eq!(text_of_label(&bar, WidgetId::Total), "2:00");
    v.facts.paused = true;
    v.facts.show_remaining = true;
    assert!(bar.apply_view(&v));
    assert_eq!(play(&bar), Icon::PlayArrow);
    assert_eq!(text_of_label(&bar, WidgetId::Total), "\u{2212}1:30");
    v.facts.ended = true;
    bar.apply_view(&v);
    assert_eq!(play(&bar), Icon::Replay);
    v.volume = 30.0;
    bar.apply_view(&v);
    assert_eq!(icon_of(&bar, WidgetId::Mute).0, Icon::VolumeDown);
    v.facts.muted = true;
    bar.apply_view(&v);
    assert_eq!(icon_of(&bar, WidgetId::Mute).0, Icon::VolumeOff);
    let volume = bar.widget(WidgetId::Volume).unwrap().slider().unwrap();
    assert_eq!(volume.value, 0.0);
    v.facts.has_subtitles = false;
    bar.apply_view(&v);
    assert_eq!(
        icon_of(&bar, WidgetId::Subtitles).0,
        Icon::ClosedCaptionDisabled
    );
}

#[test]
fn each_bar_shows_its_widgets_with_its_icon_sizes() {
    let mut bar = BottomBar::new();
    bar.set_mode(BarMode::Pip);
    bar.set_width(184.0);
    bar.apply_view(&view(60.0));
    let visible = |bar: &BottomBar| -> Vec<WidgetId> {
        let shown = bar.widgets.iter().filter(|w| w.visible);
        shown.map(|w| w.id).collect()
    };
    assert_eq!(
        visible(&bar),
        [WidgetId::PlayPause, WidgetId::Restore, WidgetId::Close]
    );
    assert_eq!(icon_of(&bar, WidgetId::PlayPause).1, theme::BAR_ICON_SIZE);
    bar.set_mode(BarMode::Compact);
    bar.set_width(484.0);
    bar.apply_view(&view(60.0));
    assert!(!visible(&bar).contains(&WidgetId::Close));
    assert_eq!(icon_of(&bar, WidgetId::PlayPause).1, 20.0);
    assert_eq!(icon_of(&bar, WidgetId::Next).1, 18.0);
}

#[test]
fn no_duration_disables_seeking_and_time_click() {
    let mut bar = BottomBar::new();
    bar.apply_view(&view(0.0));
    assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
    let total = bar.widget(WidgetId::Total).unwrap();
    assert!(total.enabled && !total.clickable);
    assert_eq!(bar.hit(300.0, 30.0), None);
}

#[test]
fn nearest_interactive_reconciles_hidden_focused_control() {
    let mut bar = BottomBar::new();
    bar.apply_view(&view(120.0));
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
        position: 7.0,
        ..view(50.0)
    });
    assert_eq!(text_of_label(&bar, WidgetId::Elapsed), "0:07");
    assert_eq!(text_of_label(&bar, WidgetId::Total), "0:50");
    let mut long = BarView {
        position: 724.0,
        ..view(7707.0)
    };
    long.facts.show_remaining = true;
    bar.apply_view(&long);
    assert_eq!(text_of_label(&bar, WidgetId::Elapsed), "12:04");
    assert_eq!(text_of_label(&bar, WidgetId::Total), "\u{2212}1:56:23");
}
