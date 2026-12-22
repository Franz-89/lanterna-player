use super::*;
use crate::panels::settings::settings_panel::PanelKey;

/// A stand-in for DirectWrite: proportional to the number of characters.
fn fake(t: &str, f: Face) -> f32 {
    t.chars().count() as f32 * if f == Face::Cap { 7.4 } else { 6.6 }
}

/// 683 x 384 dip client area at 200 % of a 1366 x 768 screen: panel width and height.
fn small() -> ShortcutsPanel {
    strings::set_language(strings::Lang::En);
    ShortcutsPanel::new(
        ShortcutsPanel::width_for(683.0),
        384.0 - 2.0 * theme::SETTINGS_INSET,
        &fake,
        false,
    )
}

fn large() -> ShortcutsPanel {
    large_for(false)
}

/// A 1920 x 1080 window at 100 %.
fn large_for(model_open: bool) -> ShortcutsPanel {
    strings::set_language(strings::Lang::En);
    ShortcutsPanel::new(
        ShortcutsPanel::width_for(1920.0),
        1080.0 - 2.0 * theme::SETTINGS_INSET,
        &fake,
        model_open,
    )
}

fn entry<'a>(groups: &'a [Group], description: &str) -> &'a Entry {
    groups
        .iter()
        .flat_map(|g| &g.entries)
        .find(|e| e.description == description)
        .unwrap()
}

#[test]
fn the_table_becomes_groups_and_lines() {
    strings::set_language(strings::Lang::En);
    let groups = groups_from(input::BINDINGS, false);
    // A video lists no 3D models topic.
    assert_eq!(groups.len(), Topic::ALL.len() - 1);
    assert_eq!(groups[0].title, "Playback");
    let play = entry(&groups, "Play / pause");
    assert_eq!(
        play.alternatives,
        vec![vec!["Space".to_string()], vec!["K".to_string()]]
    );
    assert_eq!(play.spoken, "Space or K: Play / pause");
    assert_eq!(entry(&groups, "Open file").spoken, "Ctrl+O: Open file");
    assert_eq!(
        entry(&groups, "Open file").alternatives,
        vec![vec!["Ctrl".to_string(), "O".to_string()]]
    );
    // The numpad plus looks like the plus key: one chord.
    assert_eq!(
        entry(&groups, "Zoom in").alternatives,
        vec![vec!["Ctrl".to_string(), "+".to_string()]]
    );
    assert_eq!(entry(&groups, "Turn the view").alternatives.len(), 4);
    assert_eq!(
        entry(&groups, "Turn the view").spoken,
        "Ctrl+Left arrow or Ctrl+Right arrow or Ctrl+Up arrow or Ctrl+Down arrow: Turn the view"
    );
    assert_eq!(
        entry(&groups, "Keyboard shortcuts").alternatives,
        vec![vec!["F1".to_string()]]
    );
}

#[test]
fn every_binding_shows_up_exactly_once() {
    strings::set_language(strings::Lang::En);
    let groups = groups_from(input::BINDINGS, false);
    let chords: usize = groups
        .iter()
        .flat_map(|g| &g.entries)
        .map(|e| e.alternatives.len())
        .sum();
    // The Model rows are not listed. The numpad zoom twins (2 in 360, 4 in Images), Ctrl+Numpad0 (1 in
    // Images), and the ten numpad digits fold into their twins.
    let model_rows = input::BINDINGS
        .iter()
        .filter(|b| b.scope == lanterna_core::media::profile::KeyScope::Model)
        .count();
    assert_eq!(chords, input::BINDINGS.len() - model_rows - 17);
    let images = groups
        .iter()
        .find(|g| g.title == "Images")
        .expect("Images topic present");
    assert!(
        images
            .entries
            .iter()
            .any(|e| e.description == "Start / stop slideshow")
    );
    assert!(
        images
            .entries
            .iter()
            .any(|e| e.description == "Fit / actual size")
    );
    assert!(
        images
            .entries
            .iter()
            .any(|e| e.description == "Rotate clockwise")
    );
    assert!(
        groups
            .iter()
            .all(|g| !g.title.is_empty() && g.entries.iter().all(|e| !e.description.is_empty()))
    );
}

#[test]
fn a_small_window_scrolls_in_two_columns() {
    let p = small();
    assert_eq!(p.width, 659.0);
    assert_eq!(p.columns(), 2);
    assert!(p.max_scroll() > 0.0, "{}", p.content_height());
    let widest = p
        .layout
        .placed
        .iter()
        .map(|q| q.rect.right())
        .fold(0.0, f32::max);
    assert!(widest <= p.width - theme::SETTINGS_PAD + 0.01, "{widest}");
}

#[test]
fn a_large_window_fits_without_scrolling() {
    for model_open in [false, true] {
        let p = large_for(model_open);
        assert!(p.columns() >= 3, "{}", p.columns());
        assert_eq!(
            p.max_scroll(),
            0.0,
            "model open: {model_open}, {}",
            p.content_height()
        );
        assert!(p.width <= MAX_W);
    }
}

#[test]
fn a_model_lists_its_own_keys_and_a_video_none_of_them() {
    strings::set_language(strings::Lang::En);
    let titles = |model_open| -> Vec<String> {
        groups_from(input::BINDINGS, model_open)
            .into_iter()
            .map(|g| g.title)
            .collect()
    };
    let (video, model) = (titles(false), titles(true));
    assert!(!video.contains(&"3D models".to_string()));
    assert!(model.contains(&"3D models".to_string()));
    let in_models = groups_from(input::BINDINGS, true)
        .into_iter()
        .find(|g| g.title == "3D models")
        .unwrap();
    assert!(
        in_models
            .entries
            .iter()
            .any(|e| e.description == "Turn the view"),
        "the look keys orbit a model"
    );
    assert!(!model.contains(&"Images".to_string()));
    let groups = groups_from(input::BINDINGS, true);
    assert!(
        groups
            .iter()
            .flat_map(|g| &g.entries)
            .all(|e| e.description != "Play / pause" && e.description != "Start / stop slideshow")
    );
    assert!(
        groups
            .iter()
            .flat_map(|g| &g.entries)
            .any(|e| e.description == "Information")
    );
}

#[test]
fn columns_keep_groups_whole_and_in_order() {
    for p in [small(), large()] {
        let titles: Vec<&Placed> = p
            .layout
            .placed
            .iter()
            .filter(|q| q.entry.is_none())
            .collect();
        assert_eq!(titles.len(), p.groups.len());
        let mut last = (-1.0_f32, 0usize);
        for (i, t) in titles.iter().enumerate() {
            assert_eq!(t.group, i, "reading order follows the table");
            assert!(t.rect.x >= last.0 - 0.01, "columns advance to the right");
            last = (t.rect.x, i);
        }
        // Every line of a group sits in the group's column.
        for q in &p.layout.placed {
            let title = titles.iter().find(|t| t.group == q.group).unwrap();
            assert_eq!(q.rect.x, title.rect.x);
        }
    }
}

#[test]
fn the_height_decides_the_scroll() {
    let mut p = small();
    let tall = p.content_height();
    p.set_size(p.width, tall + 100.0);
    assert_eq!(p.max_scroll(), 0.0);
    p.set_size(p.width, 200.0);
    assert!((p.max_scroll() - (tall - 200.0)).abs() < 0.01);
    p.scroll_key(Scroll::End);
    assert_eq!(p.scroll, p.max_scroll());
    p.set_size(p.width, tall + 100.0);
    assert_eq!(p.scroll, 0.0, "a taller panel pulls the scroll back");
}

#[test]
fn narrower_widths_use_fewer_columns() {
    strings::set_language(strings::Lang::En);
    let wide = ShortcutsPanel::new(1000.0, 800.0, &fake, false);
    let narrow = ShortcutsPanel::new(400.0, 800.0, &fake, false);
    assert_eq!(wide.columns(), 3);
    assert_eq!(narrow.columns(), 1);
    let mut p = ShortcutsPanel::new(1000.0, 800.0, &fake, false);
    p.set_size(400.0, 800.0);
    assert_eq!(p.columns(), 1);
}

#[test]
fn keys_scroll_and_close() {
    let mut p = small();
    p.key(PanelKey::Down);
    assert_eq!(p.scroll, LINE);
    p.key(PanelKey::Up);
    assert_eq!(p.scroll, 0.0);
    p.scroll_key(Scroll::Page(1));
    assert!(p.scroll > LINE);
    p.scroll_key(Scroll::End);
    assert_eq!(p.scroll, p.max_scroll());
    p.scroll_key(Scroll::Home);
    assert_eq!(p.scroll, 0.0);
    assert!(!p.focus_visible);
    assert_eq!(p.key(PanelKey::Tab { backwards: false }), Outcome::None);
    assert!(p.focus_visible, "the ring appears after keyboard use");
    assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
}

#[test]
fn hit_testing_finds_the_close_button_only() {
    let mut p = small();
    let (cx, cy) = p.close_rect().center();
    assert_eq!(p.hit(cx, cy), Some(Part::Close));
    assert_eq!(p.hit(30.0, 200.0), None);
    p.scroll_by(1000.0);
    assert_eq!(
        p.hit(cx, cy),
        Some(Part::Close),
        "the button does not scroll away"
    );
    p.focus_visible = true;
    assert_eq!(p.click(Part::Close), Outcome::Close);
    assert!(!p.focus_visible, "a click hides the ring");
}

#[test]
fn items_follow_the_scroll_and_read_in_order() {
    let mut p = small();
    let items = p.items();
    assert_eq!(
        items[0],
        Item {
            name: "Playback".into(),
            is_title: true,
            rect: items[0].rect
        }
    );
    assert!(items[1].name.starts_with("Space or K"));
    let before = items[1].rect.y;
    p.scroll_by(100.0);
    assert_eq!(p.items()[1].rect.y, before - 100.0);
    assert_eq!(
        items.iter().filter(|i| i.is_title).count(),
        Topic::ALL.len() - 1
    );
    assert!(
        items
            .iter()
            .filter(|i| !i.is_title)
            .all(|i| i.name.contains(": "))
    );
}

#[test]
fn keys_sit_right_of_the_description_and_long_lists_drop_below() {
    strings::set_language(strings::Lang::En);
    let groups = groups_from(input::BINDINGS, false);
    let col = 293.0;
    let play = layout_entry(entry(&groups, "Play / pause"), col, &fake);
    assert_eq!(play.height, ENTRY_H);
    assert_eq!(play.chips.len(), 2);
    assert_eq!(play.slashes.len(), 1);
    assert!(
        play.chips.iter().all(|(_, r)| r.x >= play.desc.right()),
        "keys do not overlap the description"
    );
    let last = play.chips.last().unwrap().1;
    assert!(
        (last.right() - col).abs() < 0.01,
        "keys end at the column edge"
    );
    assert!(
        play.chips
            .iter()
            .all(|(_, r)| (r.y + r.h / 2.0 - ENTRY_H / 2.0).abs() < 0.01),
        "keys are centred"
    );
    let turn = layout_entry(entry(&groups, "Turn the view"), col, &fake);
    assert!(turn.height > ENTRY_H);
    assert_eq!(turn.desc.y, 0.0, "the description stays on the first line");
    assert!(
        turn.chips
            .iter()
            .all(|(_, r)| r.y >= DESC_H && r.x >= 0.0 && r.right() <= col + 0.01)
    );
    let lines: std::collections::BTreeSet<i32> =
        turn.chips.iter().map(|(_, r)| r.y as i32).collect();
    assert!(lines.len() >= 2);
    for y in lines {
        let right = turn
            .chips
            .iter()
            .filter(|(_, r)| r.y as i32 == y)
            .map(|(_, r)| r.right())
            .fold(0.0, f32::max);
        assert!(
            (right - col).abs() < 0.01,
            "every key line is right-aligned"
        );
    }
}

#[test]
fn wide_descriptions_widen_the_columns() {
    strings::set_language(strings::Lang::En);
    let long = |t: &str, f: Face| {
        if f == Face::Desc && t.len() > 8 {
            400.0
        } else {
            fake(t, f)
        }
    };
    let p = ShortcutsPanel::new(1000.0, 800.0, &long, false);
    assert_eq!(
        p.columns(),
        2,
        "a 400 dip description leaves room for two columns only"
    );
}

#[test]
fn partitioning_balances_columns() {
    assert_eq!(partition(&[10.0, 10.0, 10.0, 10.0], 2), vec![0..2, 2..4]);
    assert_eq!(partition(&[30.0, 10.0, 10.0], 2), vec![0..1, 1..3]);
    assert_eq!(partition(&[10.0], 3), vec![0..1]);
    assert_eq!(partition(&[10.0, 10.0, 10.0], 1), vec![0..3]);
}
