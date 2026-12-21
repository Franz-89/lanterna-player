use super::*;
use crate::panels::settings::{Change, Outcome, PanelKey, PanelKind, SettingsPanel, Stop};

fn rows() -> Vec<Row> {
    remote_rows("http://192.168.1.5:4000/r/abc/", "abc", &[])
}

fn panel(height: f32) -> SettingsPanel {
    SettingsPanel::remote(rows(), height, None)
}

#[test]
fn qr_is_the_first_row_and_stop_the_last() {
    let rows = rows();
    assert_eq!(rows.first().map(|r| r.id), Some(RowId::RemoteQr));
    assert_eq!(rows.last().map(|r| r.id), Some(RowId::RemoteStop));
    let order: Vec<RowId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(
        order,
        [
            RowId::RemoteQr,
            RowId::RemoteAddress,
            RowId::RemoteCode,
            RowId::RemoteStop
        ]
    );
}

#[test]
fn qr_ends_within_a_small_window() {
    let panel = panel(700.0);
    let bottom = panel.row_top(0) + panel.rows[0].height();
    assert!(bottom < 400.0, "QR row ends at {bottom}");
}

#[test]
fn opens_on_copy_link_not_on_stop() {
    let panel = panel(700.0);
    let Stop::Row(i) = panel.focus else {
        panic!("focus on the close button");
    };
    assert_eq!(panel.rows[i].id, RowId::RemoteAddress);
    assert!(!panel.focus_visible);
}

#[test]
fn the_keyboard_reaches_the_link_and_the_button_only() {
    let panel = panel(700.0);
    let stops: Vec<Stop> = panel.stops();
    assert_eq!(stops, [Stop::Close, Stop::Row(1), Stop::Row(3)]);
}

#[test]
fn the_buttons_report_their_rows() {
    let mut panel = panel(700.0);
    assert_eq!(
        panel.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::RemoteAddress,
            index: 1
        })
    );
    panel.key(PanelKey::Down);
    assert_eq!(
        panel.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::RemoteStop,
            index: 1
        })
    );
}

#[test]
fn the_rows_carry_the_link_the_code_and_the_phones() {
    let rows = remote_rows(
        "http://192.168.1.5:4000/r/abc/",
        "abc",
        &["192.168.1.9".into(), "192.168.1.10".into()],
    );
    assert_eq!(
        rows[1].detail.as_deref(),
        Some("http://192.168.1.5:4000/r/abc/")
    );
    assert!(matches!(&rows[2].control, Control::Info { value } if value == "abc"));
    assert_eq!(rows[3].detail.as_deref(), Some("192.168.1.9\n192.168.1.10"));
    assert_eq!(
        self::rows()[3].detail.as_deref(),
        Some(i18n::text(Key::RemoteNoPhones))
    );
}

#[test]
fn the_panel_is_the_remote_one_without_a_footnote() {
    let panel = panel(700.0);
    assert_eq!(panel.kind, PanelKind::Remote);
    assert_eq!(panel.footnote_h, 0.0);
    assert_eq!(panel.kind.title(), i18n::text(Key::RemoteTitle));
    let end = panel.row_top(panel.rows.len());
    assert!(panel.content_height() - end < 10.0);
}

#[test]
fn a_new_list_of_phones_keeps_the_focus_on_the_link() {
    let mut panel = panel(700.0);
    panel.set_rows(remote_rows(
        "http://192.168.1.5:4000/r/abc/",
        "abc",
        &["10.0.0.2".into()],
    ));
    assert_eq!(panel.focus, Stop::Row(1));
}

#[test]
fn modules_are_whole_device_pixels_and_fit() {
    for hairline in [1.0_f32, 0.5, 1.0 / 3.0] {
        let step = module_step(164.0, hairline);
        assert!(step > 0.0);
        let units = step / hairline;
        assert!((units - units.round()).abs() < 1e-3, "{step} at {hairline}");
        assert!(step * (qr::SIZE + 8) as f32 <= 164.0 + 1e-3);
    }
    assert_eq!(module_step(20.0, 1.0), 0.0);
}
