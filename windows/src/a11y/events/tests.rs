use super::*;
use crate::draw::widgets::WidgetId;

fn snap(id: ElemId, name: &str, value: Option<f64>, toggle: Option<bool>) -> Snapshot {
    Snapshot {
        id,
        name: name.into(),
        value,
        toggle,
    }
}

const PLAY: ElemId = ElemId::Bar(WidgetId::PlayPause);
const SEEK: ElemId = ElemId::Bar(WidgetId::Seek);

#[test]
fn nothing_changed_raises_nothing() {
    let s = [
        snap(PLAY, "Pause", None, None),
        snap(SEEK, "Seek", Some(10.2), None),
    ];
    assert!(changes(&s, &s).is_empty());
}

#[test]
fn a_new_name_raises_a_name_change() {
    let before = [snap(PLAY, "Pause", None, None)];
    let after = [snap(PLAY, "Play", None, None)];
    assert_eq!(
        changes(&before, &after),
        vec![Change::Name {
            id: PLAY,
            old: "Pause".into(),
            new: "Play".into()
        }]
    );
}

#[test]
fn a_slider_raises_a_value_change_only_when_the_whole_number_changes() {
    let at = |v| [snap(SEEK, "Seek", Some(v), None)];
    assert!(changes(&at(10.1), &at(10.4)).is_empty());
    assert_eq!(
        changes(&at(10.4), &at(11.2)),
        vec![Change::Value {
            id: SEEK,
            old: 10.4,
            new: 11.2
        }]
    );
}

#[test]
fn a_toggle_flip_raises_a_toggle_change() {
    let row = ElemId::SettingRow(crate::panels::settings::settings_panel::RowId::RememberPosition);
    let before = [snap(row, "Remember", None, Some(false))];
    let after = [snap(row, "Remember", None, Some(true))];
    assert_eq!(
        changes(&before, &after),
        vec![Change::Toggle {
            id: row,
            old: false,
            new: true
        }]
    );
}

#[test]
fn an_element_that_appears_or_vanishes_raises_nothing() {
    let a = [snap(PLAY, "Play", None, None)];
    let b = [snap(SEEK, "Seek", Some(1.0), None)];
    assert!(changes(&a, &b).is_empty());
    assert!(changes(&b, &a).is_empty());
}

#[test]
fn one_change_of_each_kind_is_reported_once() {
    let before = [
        snap(PLAY, "Pause", None, None),
        snap(SEEK, "Seek", Some(1.0), None),
    ];
    let after = [
        snap(PLAY, "Play", None, None),
        snap(SEEK, "Seek", Some(5.0), None),
    ];
    assert_eq!(changes(&before, &after).len(), 2);
}

#[test]
fn each_on_screen_message_is_one_queued_notification() {
    let n = osd_notification("Volume 80%").expect("a notification");
    assert_eq!(n.text, "Volume 80%");
    assert_eq!(n.processing, Processing::Queued);
}

#[test]
fn an_empty_message_is_not_announced() {
    assert!(osd_notification("").is_none());
    assert!(osd_notification("  ").is_none());
}
