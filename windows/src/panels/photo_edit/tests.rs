use lanterna_core::image::edit::Adjustments;
use lanterna_core::panels::photo_edit::{EditIcon, EditPanel, PartId};
use lanterna_core::{EditStart, EditState};
use windows::Win32::Foundation::HWND;

use super::icons;
use crate::draw::Ui;
use crate::panels::settings::settings_panel::panel_texts;

const SIZE: (u32, u32) = (4000, 3000);

pub(crate) fn state(dirty: bool) -> EditState {
    EditState {
        adjustments: Adjustments::default(),
        can_undo: dirty,
        can_redo: false,
        dirty,
        analysis_ready: true,
        comparing: false,
        crop_tool: false,
        saving: false,
        output_size: SIZE,
    }
}

pub(crate) fn panel(dirty: bool) -> EditPanel {
    let start = EditStart {
        size: SIZE,
        can_overwrite: Ok(()),
        adjustments: Adjustments::default(),
    };
    EditPanel::new(&start, state(dirty), 900.0, panel_texts())
}

#[test]
fn every_icon_is_a_different_one() {
    use EditIcon::*;
    let all = [
        Crop, Light, Color, Curves, Effects, TurnLeft, TurnRight, Mirror, Undo, Redo, Reset,
        Compare,
    ];
    let icons = all.map(icons::symbol);
    for (i, icon) in icons.iter().enumerate() {
        assert!(!icons[..i].contains(icon), "{:?}", all[i]);
    }
}

#[test]
fn the_panel_has_the_height_of_the_window_and_follows_it() {
    let mut ui = Ui::new(HWND::default(), 1.0, (1400, 900)).unwrap();
    ui.open_edit(panel(false)).unwrap();
    let bottom = |ui: &Ui| {
        let parts = ui.edit_ref().unwrap().panel.parts();
        let save = parts.iter().find(|p| p.id == PartId::SaveCopy).unwrap();
        save.rect.bottom()
    };
    let tall = bottom(&ui);
    assert!(tall > 800.0 && tall < ui.settings_rect_px().h);
    ui.set_geometry(1.0, (1400, 700)).unwrap();
    ui.sync_settings_height();
    assert_eq!(bottom(&ui), tall - 200.0);
    assert_eq!(ui.picture_px(), (1400 - 384, 700));
}
