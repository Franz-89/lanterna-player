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
        WidgetId::Elapsed,
        Kind::Label {
            text: "0:00".into(),
            right_aligned: false,
        },
    );
    label.rect = Rect::new(80.0, 0.0, 50.0, 36.0);
    a.enabled = false;
    let ws = vec![a, b, label];
    assert_eq!(hit_test(&ws, 10.0, 10.0), None, "disabled");
    assert_eq!(hit_test(&ws, 50.0, 10.0), Some(WidgetId::PlayPause));
    assert_eq!(
        hit_test(&ws, 90.0, 10.0),
        None,
        "labels are not interactive"
    );
    assert_eq!(hit_test(&ws, 50.0, 100.0), None);
}
