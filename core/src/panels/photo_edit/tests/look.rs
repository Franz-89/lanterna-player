//! What the panel shows, in every state it can be in.

use super::*;
use crate::settings::ui_language::UI_LANGUAGES;

/// Every state of the panel, by name.
fn states(height: f32) -> Vec<(String, Bench)> {
    let mut all = Vec::new();
    for tab in layout::TABS {
        for (why, can) in [("free", Ok(())), ("refused", Err(Refusal::Damaged))] {
            let mut b = Bench::with(SIZE, can, height);
            b.panel.set_picture(Some([10.0, 10.0, 400.0, 300.0]), 1.0);
            if tab != PartId::TabLight {
                b.press(tab);
            }
            all.push((format!("{tab:?} {why}"), b));
        }
    }
    let mut picking = Bench::with(SIZE, Ok(()), height);
    picking.press(PartId::TabColor);
    picking.press(PartId::PickGray);
    all.push(("picking".into(), picking));
    let mut saving = Bench::with(SIZE, Err(Refusal::Raw), height);
    saving.press(PartId::SaveCopy);
    all.push(("saving".into(), saving));
    let mut failed = Bench::with(SIZE, Err(Refusal::Raw), height);
    let state = failed.state();
    failed.panel.save_finished(state, Some(&EditError::Changed));
    all.push(("failed".into(), failed));
    for dropped in [
        vec![],
        vec![Dropped::Xmp, Dropped::GainMap, Dropped::LivePhoto],
    ] {
        let mut asking = Bench::with(SIZE, Ok(()), height);
        asking.panel.ask_overwrite(Ok(dropped));
        all.push(("overwrite".into(), asking));
    }
    let mut closing = Bench::with(SIZE, Ok(()), height);
    let out = closing.panel.set_value(PartId::Contrast, 20.0);
    closing.run(out);
    closing.panel.request_close();
    all.push(("close".into(), closing));
    all
}

#[test]
fn every_part_has_a_name_in_every_language_and_a_number_of_its_own() {
    for (code, _) in UI_LANGUAGES {
        set_language(code);
        for (state, b) in states(TALL) {
            let parts = b.panel.parts();
            let mut codes: Vec<i32> = parts.iter().map(|p| p.id.code()).collect();
            codes.sort_unstable();
            codes.dedup();
            assert_eq!(codes.len(), parts.len(), "{state}: a part twice");
            for part in parts {
                assert!(
                    !part.name.trim().is_empty(),
                    "{state} {code}: {:?}",
                    part.id
                );
            }
        }
    }
}

#[test]
fn no_part_lies_over_another_or_out_of_the_panel() {
    for height in [TALL, 700.0, 560.0, 400.0, 200.0, 60.0, 0.0] {
        for (state, b) in states(height) {
            let parts = b.panel.parts();
            for (i, a) in parts.iter().enumerate() {
                assert!(
                    a.rect.x >= 0.0 && a.rect.right() <= SETTINGS_W && a.rect.w > 0.0,
                    "{state}: {:?}",
                    a.id
                );
                for b in &parts[i + 1..] {
                    // Parts that scroll may pass under fixed ones, but are cut there.
                    let (Some(x), Some(y)) = (a.visible(), b.visible()) else {
                        continue;
                    };
                    let shared = layout::overlap(x, y).map_or(0.0, |r| r.w.min(r.h));
                    assert!(
                        shared < 0.01,
                        "{state} at {height}: {:?} and {:?}",
                        a.id,
                        b.id
                    );
                }
            }
        }
    }
}

#[test]
fn everything_can_be_scrolled_into_view_in_a_low_panel() {
    for (state, mut b) in states(330.0) {
        let view = b.panel.viewport();
        assert!(view.bottom() <= 330.0 && view.h > 0.0, "{state}");
        b.panel.wheel(1e6);
        assert_eq!(b.panel.scroll(), b.panel.max_scroll());
        let parts = b.panel.parts();
        let last = parts
            .iter()
            .filter(|p| p.clip == view)
            .map(|p| p.rect.bottom())
            .fold(0.0, f32::max);
        assert!(last <= view.bottom() + 0.01, "{state}: {last}");
    }
}

#[test]
fn the_footer_stays_while_there_is_room_and_scrolls_when_there_is_none() {
    let tall = Bench::new();
    assert!(tall.panel.footer_top().is_some_and(|y| y < TALL));
    let low = Bench::with(SIZE, Ok(()), 300.0);
    assert_eq!(low.panel.footer_top(), None);
    assert!(low.panel.max_scroll() > 0.0);
    assert!(low.panel.parts().iter().any(|p| p.id == PartId::SaveCopy));
}

#[test]
fn sizes_that_make_no_sense_break_nothing() {
    for height in [f32::NAN, f32::INFINITY, -5.0] {
        let mut b = Bench::with((0, 0), Ok(()), height);
        b.panel.set_picture(Some([f64::NAN; 4]), f64::NAN);
        b.press(PartId::TabCrop);
        assert!(b.panel.crop_frame().is_none());
        b.panel.wheel(f32::NAN);
        assert_eq!(b.panel.scroll(), 0.0);
        assert!(b.panel.hit(f32::NAN, f32::NAN).is_none());
        b.down(f32::NAN, 0.0);
        b.up(0.0, f32::NAN);
        b.press(PartId::ShapeSquare);
        b.press(PartId::TurnLeft);
        assert!(b.a().crop.width.is_finite());
    }
}

#[test]
fn a_slider_says_its_name_its_value_and_its_range() {
    set_language("en");
    let mut b = Bench::new();
    let out = b.panel.set_value(PartId::Exposure, 1.5);
    b.run(out);
    let part = b.part(PartId::Exposure);
    assert_eq!((&*part.name, &*part.value), ("Exposure", "+1.50"));
    let PartKind::Slider {
        fraction,
        origin,
        range,
        ..
    } = part.kind
    else {
        panic!()
    };
    assert!((fraction - 0.75).abs() < 1e-6);
    assert_eq!(origin, 0.5, "filled from the middle");
    assert_eq!((range.min, range.max, range.step), (-3.0, 3.0, 0.05));
    b.press(PartId::TabEffects);
    let amount = b.part(PartId::EffectAmount);
    assert!(!amount.enabled, "no effect, no amount");
    b.press(PartId::EffectSepia);
    assert!(b.part(PartId::EffectAmount).enabled);
    assert_eq!(b.part(PartId::EffectAmount).value, "100");
}

#[test]
fn one_choice_of_every_group_is_selected() {
    for (state, b) in states(TALL) {
        if b.panel.page().is_some() {
            continue;
        }
        for group in [
            &layout::TABS[..],
            &layout::SHAPES,
            &layout::ORIENTATIONS,
            &layout::CHANNELS,
            &layout::EFFECTS,
        ] {
            let selected = b
                .panel
                .parts()
                .iter()
                .filter(|p| group.contains(&p.id))
                .map(|p| match p.kind {
                    PartKind::Tab { selected, .. } | PartKind::Segment { selected } => selected,
                    ref kind => panic!("{kind:?}"),
                })
                .collect::<Vec<_>>();
            assert!(
                selected.is_empty() || selected.iter().filter(|s| **s).count() == 1,
                "{state}"
            );
        }
    }
}

#[test]
fn every_value_of_core_has_a_text() {
    use crate::CoreError;
    let refusals = [
        Refusal::Animation,
        Refusal::Raw,
        Refusal::HdrPhoto,
        Refusal::MotionPhoto,
        Refusal::LivePhoto,
        Refusal::Format,
        Refusal::OtherFormat,
        Refusal::OtherPictures,
        Refusal::System,
        Refusal::Damaged,
        Refusal::ReadOnly,
        Refusal::Original,
        Refusal::JpegName,
        Refusal::PngName,
        Refusal::NotAPicture,
        Refusal::SphereView,
        Refusal::ClipPlaying,
    ];
    let dropped = [
        Dropped::ExifDamaged,
        Dropped::ExifTooLarge,
        Dropped::Xmp,
        Dropped::Exif,
        Dropped::Regions,
        Dropped::OtherPictures,
        Dropped::Iptc,
        Dropped::Comments,
        Dropped::GainMap,
        Dropped::MotionClip,
        Dropped::LivePhoto,
        Dropped::Transparency,
    ];
    let errors = [
        EditError::NotEditable(Refusal::Raw),
        EditError::NotOverwritable(Refusal::Raw),
        EditError::Changed,
        EditError::NotWritable,
        EditError::Cancelled,
        EditError::Failed(CoreError::Io(String::new())),
    ];
    let ids = refusals
        .map(refusal_id)
        .into_iter()
        .chain(dropped.map(dropped_id))
        .chain(errors.iter().map(error_id));
    for id in ids {
        assert!(crate::panels::text_ids().contains(&id), "{id}");
        for (code, _) in UI_LANGUAGES {
            assert!(!t_in(code, id).is_empty());
        }
    }
    set_language("en");
    let file = std::path::Path::new("photos/beach (edited).jpg");
    assert_eq!(saved_text(&t, file, &[]), "Saved as beach (edited).jpg");
    // The other losses of a copy are not in the message.
    assert_eq!(
        saved_text(&t, file, &[Dropped::Xmp]),
        "Saved as beach (edited).jpg"
    );
    assert_eq!(
        saved_text(&t, file, &[Dropped::Xmp, Dropped::Transparency]),
        "Saved without the transparency, as beach (edited).jpg"
    );
}
