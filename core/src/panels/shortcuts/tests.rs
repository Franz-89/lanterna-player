use super::*;
use crate::input::{Platform, Topic, shortcut_groups};
use crate::panels::tests::{set_language, t};

/// A stand-in for the text engine: proportional to the number of characters.
fn fake(t: &str, f: Face) -> f32 {
    t.chars().count() as f32 * if f == Face::Cap { 7.4 } else { 6.6 }
}

fn groups(model_open: bool) -> Vec<Group> {
    shortcut_groups(Platform::Windows, &t, model_open)
}

/// 683 x 384 dip client area at 200 % of a 1366 x 768 screen: panel width and height.
fn small() -> ShortcutsPanel {
    set_language("en");
    ShortcutsPanel::new(
        groups(false),
        ShortcutsPanel::width_for(683.0),
        384.0 - 2.0 * SETTINGS_INSET,
        &fake,
    )
}

fn large() -> ShortcutsPanel {
    set_language("en");
    ShortcutsPanel::new(
        groups(false),
        ShortcutsPanel::width_for(1920.0),
        1080.0 - 2.0 * SETTINGS_INSET,
        &fake,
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
    set_language("en");
    let groups = groups(false);
    // The keys of a 3D model are listed only while one is open.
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
fn the_picture_keys_have_their_own_group() {
    set_language("en");
    let groups = groups(false);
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
    assert!(widest <= p.width - SETTINGS_PAD + 0.01, "{widest}");
}

#[test]
fn a_large_window_fits_without_scrolling() {
    let p = large();
    assert!(p.columns() >= 3, "{}", p.columns());
    assert_eq!(p.max_scroll(), 0.0, "{}", p.content_height());
    assert!(p.width <= MAX_W);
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
    set_language("en");
    let wide = ShortcutsPanel::new(groups(false), 1000.0, 800.0, &fake);
    let narrow = ShortcutsPanel::new(groups(false), 400.0, 800.0, &fake);
    assert_eq!(wide.columns(), 3);
    assert_eq!(narrow.columns(), 1);
    let mut p = ShortcutsPanel::new(groups(false), 1000.0, 800.0, &fake);
    p.set_size(400.0, 800.0);
    assert_eq!(p.columns(), 1);
}

#[test]
fn keys_scroll_and_close() {
    let mut p = small();
    p.key(PanelKey::Down);
    assert_eq!(p.scroll, WHEEL_STEP);
    p.key(PanelKey::Up);
    assert_eq!(p.scroll, 0.0);
    p.scroll_key(Scroll::Page(1));
    assert!(p.scroll > WHEEL_STEP);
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
fn activating_without_the_ring_does_nothing() {
    let mut p = small();
    assert_eq!(p.key(PanelKey::Activate), Outcome::None);
    assert!(!p.focus_visible);
    p.key(PanelKey::Right);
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
    set_language("en");
    let groups = groups(false);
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
    set_language("en");
    let long = |t: &str, f: Face| {
        if f == Face::Desc && t.len() > 8 {
            400.0
        } else {
            fake(t, f)
        }
    };
    let p = ShortcutsPanel::new(groups(false), 1000.0, 800.0, &long);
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

#[test]
fn a_model_has_a_shorter_list_with_its_own_keys() {
    set_language("en");
    let groups = groups(true);
    let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
    assert!(titles.contains(&t("model_files")));
    assert!(!titles.contains(&"Seeking"));
    assert_eq!(entry(&groups, t("model_wireframe")).alternatives, [["W"]]);
    let panel = ShortcutsPanel::new(groups, 1000.0, 800.0, &fake).with_model_open(true);
    assert!(panel.model_open);
}
