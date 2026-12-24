//! The keyboard: the walk, the runs of keys, the shortcuts.

use super::*;
use crate::input::{Key, Mods, Platform};

const TAB: EditKey = EditKey::Tab { backwards: false };
const BACK: EditKey = EditKey::Tab { backwards: true };

const PRIMARY: Mods = Mods {
    primary: true,
    control: false,
    shift: false,
    alt: false,
};

fn walk(b: &mut Bench, key: EditKey) -> Vec<PartId> {
    let first = b.panel.focus();
    let mut seen = vec![first];
    loop {
        b.key(key);
        let id = b.panel.focus();
        if id == first {
            return seen;
        }
        assert!(!seen.contains(&id), "{id:?} twice before the first again");
        seen.push(id);
    }
}

#[test]
fn tab_walks_the_parts_in_their_order_and_round() {
    let mut b = Bench::new();
    let expected = [
        PartId::TabLight,
        PartId::Enhance,
        PartId::Exposure,
        PartId::Contrast,
        PartId::Highlights,
        PartId::Shadows,
        PartId::Compare,
        PartId::SaveCopy,
        PartId::Close,
    ];
    assert_eq!(walk(&mut b, TAB), expected);
    assert!(b.panel.focus_visible);
    let mut backwards = expected;
    backwards[1..].reverse();
    assert_eq!(walk(&mut b, BACK), backwards);
}

#[test]
fn the_frame_of_the_crop_is_a_stop_after_the_tabs() {
    let mut b = Bench::new();
    b.press(PartId::TabCrop);
    b.panel.focus_part(PartId::TabCrop);
    let stops = walk(&mut b, TAB);
    assert!(!stops.contains(&PartId::CropFrame), "no picture yet");
    b.panel.set_picture(Some([0.0, 0.0, 400.0, 300.0]), 1.0);
    b.key(TAB);
    assert_eq!(b.panel.focus(), PartId::CropFrame);
    b.key(TAB);
    assert_eq!(b.panel.focus(), PartId::ShapeFree);
    b.key(BACK);
    b.panel.set_picture(None, 1.0);
    assert_eq!(b.panel.focus(), PartId::ShapeFree, "gone with the picture");
}

#[test]
fn the_focused_part_is_always_in_view() {
    for tab in layout::TABS {
        for height in [330.0, 420.0, 600.0] {
            let mut b = Bench::with(SIZE, Ok(()), height);
            b.press(tab);
            b.panel.focus_part(tab);
            for key in [TAB, BACK] {
                for _ in 0..30 {
                    b.key(key);
                    let part = b.part(b.panel.focus());
                    let shown = part.visible().expect("out of sight");
                    let whole = part.rect.h.min(part.clip.h);
                    assert!(
                        shown.h >= whole - 5.0,
                        "{tab:?} {height}: {:?} {shown:?}",
                        part.id
                    );
                }
            }
        }
    }
}

#[test]
fn a_run_of_keys_is_one_step_and_the_pause_ends_it() {
    let mut b = Bench::new();
    b.panel.focus_part(PartId::Contrast);
    let mut out = b.key(EditKey::Right);
    for _ in 0..9 {
        out.extend(b.key_with(KeyPress {
            repeat: true,
            ..EditKey::Right.into()
        }));
    }
    assert!((b.a().contrast - 0.1).abs() < 1e-6);
    assert_eq!(out[0], EditRequest::BeginGesture);
    assert_eq!(sets(&out), 10);
    assert!(!out.contains(&EditRequest::Commit));
    assert!(b.panel.settles());
    assert_eq!(b.settle(), [EditRequest::Commit]);
    assert!(!b.panel.settles());
    assert!(b.settle().is_empty());
    b.key(EditKey::PageDown);
    assert!(b.a().contrast.abs() < 1e-6);
    // Another part begins a step of its own.
    b.panel.focus_part(PartId::Shadows);
    b.key(EditKey::End);
    b.settle();
    assert_eq!(b.a().shadows, 1.0);
    assert_eq!(b.steps(), 3);
}

#[test]
fn undo_in_the_middle_of_a_run_takes_the_run_back() {
    let mut b = Bench::new();
    b.panel.focus_part(PartId::Contrast);
    b.key(EditKey::Right);
    b.key(EditKey::Right);
    let out = b
        .panel
        .editor_key(Platform::Windows, Key::Char('z'), PRIMARY)
        .unwrap();
    assert_eq!(out, [EditRequest::Commit, EditRequest::Undo]);
    b.run(out);
    assert_eq!(*b.a(), Adjustments::default());
}

#[test]
fn delete_sets_the_neutral_value() {
    let mut b = Bench::new();
    let out = b.panel.set_value(PartId::Exposure, 2.0);
    b.run(out);
    b.panel.focus_part(PartId::Exposure);
    b.key(EditKey::Delete);
    assert_eq!(b.a().exposure, 0.0);
    assert_eq!(b.steps(), 2);
}

#[test]
fn the_arrows_choose_in_a_group() {
    let mut b = Bench::new();
    assert_eq!(b.panel.focus(), PartId::TabLight);
    assert_eq!(b.key(EditKey::Left), [EditRequest::CropTool(true)]);
    assert_eq!(b.panel.focus(), PartId::TabCrop);
    b.key(EditKey::Left);
    assert_eq!(b.panel.tab(), Tab::Effects);
    b.panel.focus_part(PartId::EffectSepia);
    assert_eq!(b.panel.focus(), PartId::EffectNone, "the chosen one");
    for _ in 0..3 {
        b.key(EditKey::Right);
    }
    assert_eq!(b.a().effect, crate::image::edit::Effect::Warm);
    assert_eq!(b.panel.focus(), PartId::EffectWarm);
    b.settle();
    assert_eq!(b.steps(), 1, "a run of choices");
}

#[test]
fn keys_that_no_part_takes_scroll() {
    let mut b = Bench::with(SIZE, Ok(()), 420.0);
    b.key(EditKey::End);
    assert!(b.panel.scroll() > 0.0);
    assert_eq!(b.panel.scroll(), b.panel.max_scroll());
    b.key(EditKey::Home);
    assert_eq!(b.panel.scroll(), 0.0);
    b.key(EditKey::PageDown);
    assert!(b.panel.scroll() > 0.0);
}

#[test]
fn enter_acts_once_however_long_it_is_held() {
    let mut b = Bench::new();
    b.panel.focus_part(PartId::Enhance);
    assert_eq!(b.key(EditKey::Enter), [EditRequest::Enhance]);
    let held = KeyPress {
        repeat: true,
        ..EditKey::Enter.into()
    };
    assert!(b.key_with(held).is_empty());
    b.panel.focus_part(PartId::Compare);
    assert_eq!(b.key(EditKey::Space), [EditRequest::Compare(true)]);
    assert_eq!(b.key(EditKey::Space), [EditRequest::Compare(false)]);
}

#[test]
fn the_shortcuts_of_the_editor() {
    let shifted = Mods {
        shift: true,
        ..PRIMARY
    };
    let alt = Mods {
        alt: true,
        ..PRIMARY
    };
    let mut b = Bench::new();
    let out = b.panel.set_value(PartId::Contrast, 10.0);
    b.run(out);
    let mut press = |platform, key, mods| {
        let out = b.panel.editor_key(platform, key, mods)?;
        Some(b.run(out))
    };
    let win = Platform::Windows;
    let undo = Some(vec![EditRequest::Undo]);
    let redo = Some(vec![EditRequest::Redo]);
    let nothing = Some(Vec::new());
    assert_eq!(press(win, Key::Char('z'), PRIMARY), undo);
    assert_eq!(press(win, Key::Char('z'), PRIMARY), nothing, "disabled");
    assert_eq!(press(win, Key::Char('z'), shifted), redo);
    assert_eq!(press(win, Key::Char('z'), PRIMARY), undo);
    assert_eq!(press(Platform::MacOs, Key::Char('y'), PRIMARY), None);
    assert_eq!(press(win, Key::Char('y'), PRIMARY), redo);
    for (key, mods) in [
        (Key::Char('z'), Mods::default()),
        (Key::Char('e'), Mods::default()),
        (Key::Char('s'), shifted),
        (Key::Space, Mods::default()),
        (Key::Char('z'), alt),
    ] {
        assert_eq!(press(win, key, mods), None, "{key:?}");
    }
    let save = Some(vec![EditRequest::Save(EditSave::Copy)]);
    assert_eq!(press(win, Key::Char('s'), PRIMARY), save);
    assert_eq!(
        press(win, Key::Char('s'), PRIMARY),
        nothing,
        "one at a time"
    );
}

#[test]
fn escape_leaves_the_innermost() {
    let mut b = Bench::new();
    let (x, y) = b.on_track(PartId::Contrast, Some(0.8));
    b.down(x, y);
    assert_eq!(b.key(EditKey::Escape), [EditRequest::Undo], "the drag");
    assert_eq!(*b.a(), Adjustments::default());
    assert!(b.to(x + 9.0, y).is_empty() && b.up(x, y).is_empty());
    b.press(PartId::TabColor);
    b.press(PartId::PickGray);
    assert_eq!(b.key(EditKey::Escape), [EditRequest::PickGray(false)]);
    b.panel.ask_overwrite(Ok(Vec::new()));
    assert!(b.key(EditKey::Escape).is_empty());
    assert_eq!(b.panel.page(), None);
    assert_eq!(b.key(EditKey::Escape), [EditRequest::Close]);
}
