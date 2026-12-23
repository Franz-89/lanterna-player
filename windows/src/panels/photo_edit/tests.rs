use lanterna_core::image::edit::Adjustments;
use lanterna_core::panels::photo_edit::{
    EditIcon, EditKey, EditPanel, EditRequest, Page, PartId, PartKind, Tab,
};
use lanterna_core::{EditSave, EditStart, EditState, MediaProfile};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_DOWN, VK_LEFT, VK_RETURN, VK_TAB};

use super::requests::Queue;
use super::{crop, draw, icons, input, open, picture};
use crate::draw::Ui;
use crate::input::Mods;
use crate::panels::settings::settings_panel::panel_texts;
use crate::platform::util::Rect;
use crate::theme;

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

fn set(exposure: f32) -> EditRequest {
    EditRequest::Set(Adjustments {
        exposure,
        ..Adjustments::default()
    })
}

#[test]
fn changes_that_pile_up_become_the_last_one() {
    let queue = Queue::default();
    assert_eq!(
        queue.push(vec![EditRequest::BeginGesture, set(0.1)]),
        (1, true)
    );
    assert_eq!(
        queue.push(vec![set(0.2)]),
        (2, false),
        "one job empties the queue"
    );
    queue.push(vec![set(0.3)]);
    queue.push(vec![EditRequest::Commit]);
    let (requests, sent) = queue.take();
    assert_eq!(
        requests,
        [EditRequest::BeginGesture, set(0.3), EditRequest::Commit]
    );
    assert_eq!(sent, 4);
    assert_eq!(queue.push(Vec::new()), (5, true), "asks for the state only");
}

#[test]
fn the_changes_of_two_gestures_are_not_merged() {
    let queue = Queue::default();
    let gesture = |value| vec![EditRequest::BeginGesture, set(value), EditRequest::Commit];
    queue.push(gesture(0.1));
    queue.push(gesture(0.2));
    queue.push(vec![EditRequest::Undo, set(0.4)]);
    let expected = [
        gesture(0.1),
        gesture(0.2),
        vec![EditRequest::Undo, set(0.4)],
    ]
    .concat();
    assert_eq!(queue.take().0, expected);
}

#[test]
fn another_panel_waits_for_the_answer_about_unsaved_changes() {
    // Nothing to lose: it closes at once.
    let requests = panel(false).request_close();
    assert!(requests.contains(&EditRequest::Close));

    let mut asked = panel(true);
    assert!(!asked.request_close().contains(&EditRequest::Close));
    assert_eq!(asked.page(), Some(Page::Close));
    assert!(open::still_leaving(asked.page(), false));
    assert!(
        asked
            .press(PartId::PageDiscard)
            .contains(&EditRequest::Close)
    );

    let mut stays = panel(true);
    stays.request_close();
    stays.press(PartId::PageBack);
    assert!(
        !open::still_leaving(stays.page(), false),
        "what waited is forgotten"
    );

    let mut saves = panel(true);
    saves.request_close();
    let requests = saves.press(PartId::PageSaveCopy);
    assert!(requests.contains(&EditRequest::Save(EditSave::Copy)));
    assert!(open::still_leaving(saves.page(), true), "until it is saved");
    let requests = saves.save_finished(state(false), None);
    assert!(requests.contains(&EditRequest::Close));
}

#[test]
fn an_open_editor_leaves_only_zoom_and_pan_of_the_viewer() {
    let all = MediaProfile {
        rotate: true,
        slideshow: true,
        view360: true,
        fill_screen: true,
        aspect: true,
        cast: true,
        zoom_pan: true,
        edit: true,
        ..MediaProfile::default()
    };
    let expected = MediaProfile {
        rotate: false,
        slideshow: false,
        view360: false,
        fill_screen: false,
        aspect: false,
        cast: false,
        ..all
    };
    assert_eq!(open::profile_while_editing(all), expected);
}

#[test]
fn the_keys_of_the_panel() {
    let plain = Mods::default();
    let alt = Mods { alt: true, ..plain };
    let ctrl = Mods {
        primary: true,
        ..plain
    };
    assert_eq!(input::edit_key_of(VK_LEFT.0, false), Some(EditKey::Left));
    assert_eq!(
        input::edit_key_of(VK_TAB.0, true),
        Some(EditKey::Tab { backwards: true })
    );
    assert_eq!(
        input::edit_key_of(VK_DELETE.0, false),
        Some(EditKey::Delete)
    );
    assert_eq!(input::edit_key_of(VK_RETURN.0, false), Some(EditKey::Enter));
    assert_eq!(input::edit_key_of(u16::from(b'M'), false), None);
    assert_eq!(input::edit_key_of(VK_DOWN.0, false), Some(EditKey::Down));

    assert!(input::takes_key(EditKey::Left, plain, false));
    assert!(input::takes_key(EditKey::Left, alt, true));
    assert!(!input::takes_key(EditKey::Left, alt, false));
    assert!(!input::takes_key(EditKey::Enter, alt, true));
    assert!(!input::takes_key(EditKey::Left, ctrl, true));
}

#[test]
fn the_picture_is_beside_the_panel_where_there_is_room() {
    let panel = theme::SETTINGS_W + 2.0 * theme::SETTINGS_INSET;
    assert_eq!(picture::picture_width(1600, 1.0), 1600 - panel as i32);
    assert_eq!(picture::picture_width(1600, 2.0), 1600 - 2 * panel as i32);
    assert_eq!(picture::picture_width(480, 1.0), 480, "under the panel");
}

#[test]
fn the_dark_covers_everything_outside_the_frame_once() {
    let size = (800.0, 600.0);
    let area = |rects: &[Rect]| rects.iter().map(|r| r.w * r.h).sum::<f32>();
    let frame = Rect::new(100.0, 50.0, 300.0, 200.0);
    let dark = crop::outside(size, frame);
    assert_eq!(area(&dark), 800.0 * 600.0 - 300.0 * 200.0);
    // Zoomed in, the frame reaches out of the window.
    let dark = crop::outside(size, Rect::new(-50.0, -50.0, 2000.0, 300.0));
    assert_eq!(area(&dark), 800.0 * 350.0);
    assert!(dark.iter().all(|r| r.w >= 0.0 && r.h >= 0.0));
}

#[test]
fn a_frame_on_the_border_of_the_window_shows_whole() {
    let size = (800.0, 600.0);
    let at_border = crop::whole_at_the_border(Rect::new(0.0, 100.0, 800.0, 400.0), size, 2.0);
    assert_eq!(at_border, Rect::new(2.0, 100.0, 796.0, 400.0));
    let zoomed_in = Rect::new(-300.0, -200.0, 2000.0, 1500.0);
    assert_eq!(crop::whole_at_the_border(zoomed_in, size, 2.0), zoomed_in);
}

#[test]
fn the_name_of_an_icon_stays_inside_the_panel() {
    for x in [0.0, 170.0, theme::SETTINGS_W - 40.0] {
        for y in [0.0, 400.0] {
            let part = Rect::new(x, y, 40.0, 40.0);
            let tip = draw::tip_rect(part, 150.0);
            assert!(tip.x >= 0.0 && tip.right() <= theme::SETTINGS_W);
            assert!(tip.bottom() <= part.y || tip.y >= part.bottom());
        }
    }
}

#[test]
fn every_icon_has_a_stand_in_of_its_own() {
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

#[test]
fn the_histogram_is_wanted_on_the_curves_only() {
    let mut panel = panel(false);
    assert!(!panel.wants_histogram());
    panel.press(PartId::TabCurves);
    assert_eq!(panel.tab(), Tab::Curves);
    assert!(panel.wants_histogram());
    let parts = panel.parts();
    assert!(parts.iter().any(|p| matches!(p.kind, PartKind::Graph(_))));
}
