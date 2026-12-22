use super::*;
use crate::strings::{Lang, set_language};

fn video() -> MenuState {
    MenuState {
        has_media: true,
        load_id: Some(1),
        profile: lc::MediaProfile::for_kind(lc::MediaKind::Video).into(),
        ..empty_menu_state()
    }
}

fn titles(list: &[MenuEntry]) -> Vec<&str> {
    list.iter()
        .map(|e| match e {
            MenuEntry::Item { title, .. } | MenuEntry::Submenu { title, .. } => title.as_str(),
            MenuEntry::Separator => "-",
        })
        .collect()
}

#[test]
fn the_context_menu_crosses_the_bridge_in_the_language_of_the_interface() {
    set_language(Lang::En);
    let menu = context_menu_entries(video());
    assert_eq!(
        titles(&menu)[..4],
        ["Audio", "Subtitles", "Playback", "Video"]
    );
    let MenuEntry::Submenu { items, .. } = &menu[3] else {
        panic!("Video is a submenu");
    };
    assert!(items.iter().any(|e| matches!(
        e,
        MenuEntry::Item { action: MenuAction::Screenshot, key: Some(k), enabled: true, .. }
            if k.mods.command && k.mods.shift
    )));
}

#[test]
fn no_text_of_the_menus_is_missing() {
    set_language(Lang::En);
    for id in core::text_ids(MacOs) {
        assert_ne!(by_id(id), id);
    }
}

#[test]
fn the_state_reaches_the_rules_and_the_entries() {
    set_language(Lang::En);
    let mut s = video();
    s.chapters = vec![Chapter {
        title: "Opening".into(),
        start: 65.0,
    }];
    s.chapter_current = Some(0);
    s.speech.translate = TranslateAvailability::Ready;
    s.speech.translate_target = "it".into();
    s.log_colors = "lut:/x/a.cube".into();
    let chapters = menu_part_entries(MenuPart::Chapters, s.clone());
    assert!(
        matches!(&chapters[0], MenuEntry::Item { action: MenuAction::Chapter(0), detail: Some(d), checked: true, enabled: true, .. } if d == "1:05")
    );
    let subtitles = menu_part_entries(MenuPart::Subtitles, s.clone());
    assert_eq!(titles(&subtitles).last(), Some(&"Translate into Italian"));
    let logs = menu_part_entries(MenuPart::LogColors, s.clone());
    assert!(matches!(
        logs.last(),
        Some(MenuEntry::Item { checked: true, .. })
    ));
    // The chapters of a file belong to its load.
    s.load_id = None;
    assert!(menu_part_entries(MenuPart::Chapters, s).is_empty());
}

#[test]
fn a_page_without_a_reason_gives_way_to_its_parent() {
    let page = gear_content(GearPage::Audio, video());
    assert_eq!(page.page, GearPage::Root);
    assert_eq!(page.title, None);
    assert_eq!(gear_content(GearPage::Sleep, video()).page, GearPage::Sleep);
    assert_eq!(
        gear_page_parent(GearPage::SecondarySubtitles),
        Some(GearPage::Subtitles)
    );
}

#[test]
fn the_a_b_repeat_takes_two_points_and_clears() {
    let a = ab_loop_after(AbLoop::Off, 5.0);
    let range = ab_loop_after(a, 2.0);
    assert_eq!((a, range), (AbLoop::Point(5.0), AbLoop::Range(2.0, 5.0)));
    assert_eq!(ab_loop_after(range, 9.0), AbLoop::Off);
}
