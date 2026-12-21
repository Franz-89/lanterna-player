use super::*;

fn button(id: WidgetId, x: f32) -> Widget {
    let mut w = Widget::new(
        id,
        Kind::IconButton {
            icon: Icon::PlayArrow,
            size: 24.0,
        },
    );
    w.rect = Rect::new(x, 0.0, 40.0, 40.0);
    w
}

#[test]
fn hit_test_picks_enabled_interactive_widget() {
    let mut a = button(WidgetId::Previous, 0.0);
    let b = button(WidgetId::PlayPause, 40.0);
    let mut label = Widget::new(
        WidgetId::Time,
        Kind::Label {
            text: "00:00 / 00:00".into(),
            right_aligned: false,
        },
    );
    label.rect = Rect::new(80.0, 0.0, 50.0, 36.0);
    a.enabled = false;
    let ws = vec![a, b, label];
    assert_eq!(hit_test(&ws, 10.0, 10.0, 28.0), None, "disabled");
    assert_eq!(hit_test(&ws, 50.0, 10.0, 28.0), Some(WidgetId::PlayPause));
    assert_eq!(
        hit_test(&ws, 90.0, 10.0, 28.0),
        None,
        "labels are not interactive"
    );
    assert_eq!(hit_test(&ws, 50.0, 100.0, 28.0), None);
}

#[test]
fn slider_has_taller_hit_target_and_maps_fractions() {
    let mut s = Widget::new(
        WidgetId::Seek,
        Kind::Slider(Slider {
            value: 0.0,
            buffered: 0.0,
            loop_points: None,
            ticks: vec![],
            track_h: 4.0,
            track_hover_h: 6.0,
        }),
    );
    s.rect = Rect::new(100.0, 26.0, 400.0, 4.0);
    let ws = vec![s.clone()];
    assert_eq!(hit_test(&ws, 300.0, 20.0, 28.0), Some(WidgetId::Seek));
    assert_eq!(hit_test(&ws, 300.0, 50.0, 28.0), None);
    assert_eq!(s.fraction_at(100.0), 0.0);
    assert_eq!(s.fraction_at(300.0), 0.5);
    assert_eq!(s.fraction_at(900.0), 1.0);
    assert_eq!(s.fraction_at(-5.0), 0.0);
}

#[test]
fn chapter_segments() {
    assert_eq!(track_segments(&[]), vec![(0.0, 1.0)]);
    assert_eq!(
        track_segments(&[0.0, 0.5, 0.5, 1.0, 2.0]),
        vec![(0.0, 0.5), (0.5, 1.0)]
    );
    assert_eq!(
        track_segments(&[0.75, 0.25]),
        vec![(0.0, 0.25), (0.25, 0.75), (0.75, 1.0)]
    );
}
