use super::*;
use crate::panels::settings::{PanelKind, PanelTexts, SettingsPanel, Stop};
use crate::panels::tests::{setting, t};

fn panel() -> SettingsPanel {
    let texts = PanelTexts {
        text: t,
        note_height: std::rc::Rc::new(|_, _| 16.0),
        setting: setting(),
    };
    let rows = remote_rows("http://192.168.1.5:4000/r/abc/", "abc", &[], &t);
    SettingsPanel::new(PanelKind::Remote, rows, 700.0, texts)
}

#[test]
fn the_code_is_first_and_stays_in_a_small_window_and_the_stop_button_is_last() {
    let p = panel();
    assert_eq!(p.rows().first().map(|r| r.id), Some(RowId::RemoteQr));
    assert_eq!(p.rows().last().map(|r| r.id), Some(RowId::RemoteStop));
    assert!(p.row_top(0) + p.row_height(0) < 400.0);
}

#[test]
fn it_opens_on_the_link_and_not_on_the_stop_button() {
    let p = panel();
    let Stop::Row(i) = p.focus else {
        panic!("focus on the close button");
    };
    assert_eq!(p.rows()[i].id, RowId::RemoteAddress);
    assert!(!p.focus_visible);
}

#[test]
fn the_connected_phones_are_listed_one_a_line() {
    let detail = |clients: &[String]| {
        remote_rows("a", "c", clients, &t)
            .pop()
            .and_then(|r| r.detail)
    };
    assert_eq!(detail(&[]).as_deref(), Some(t("remote_no_phones")));
    let two = ["1.1.1.1".to_owned(), "2.2.2.2".to_owned()];
    assert_eq!(detail(&two).as_deref(), Some("1.1.1.1\n2.2.2.2"));
}

#[test]
fn the_modules_are_whole_pixels_inside_the_plate() {
    let mut matrix = [[false; qr::SIZE]; qr::SIZE];
    matrix[0][0] = true;
    matrix[0][1] = true;
    matrix[qr::SIZE - 1][qr::SIZE - 1] = true;
    let rect = Rect::new(24.0, 100.0, 312.0, 164.0);
    for pixel in [1.0, 0.5, 1.0 / 1.5] {
        let shape = qr_shape(rect, &matrix, pixel).unwrap();
        let step = shape.plate.w / (qr::SIZE + 2 * QUIET) as f32;
        let whole = step / pixel;
        assert!((whole - whole.round()).abs() < 1e-3, "{pixel}: {step}");
        assert!(shape.plate.h <= rect.h);
        assert_eq!(shape.dark.len(), 2, "a run is one rectangle");
        assert!((shape.dark[0].w - 2.0 * step).abs() < 1e-3);
        for dark in &shape.dark {
            assert!(dark.x >= shape.plate.x + QUIET as f32 * step - 1e-3);
            assert!(dark.bottom() <= shape.plate.bottom() - QUIET as f32 * step + 1e-3);
        }
    }
    assert_eq!(
        qr_shape(Rect::new(0.0, 0.0, 20.0, 20.0), &matrix, 1.0),
        None
    );
}
