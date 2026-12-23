use super::*;
use crate::menus::menu::{ChapterItem, MenuFacts, SecondaryMenu, SleepMenu, TrackItem};
use crate::strings;
use lanterna_core::media::commands::SPEEDS;
use lanterna_core::media::sleep::SleepSetting;

fn sample_state(audio_count: usize, subtitle_count: usize) -> MenuState {
    let audio = (1..=audio_count)
        .map(|i| TrackItem {
            id: i as i64,
            label: format!("Audio {i}"),
        })
        .collect();
    let subtitles = (1..=subtitle_count)
        .map(|i| TrackItem {
            id: 10 + i as i64,
            label: format!("Sub {i}"),
        })
        .collect();
    MenuState {
        facts: MenuFacts {
            has_media: true,
            ..MenuFacts::default()
        },
        audio,
        audio_current: (audio_count > 0).then_some(1),
        subtitles,
        subtitle_current: None,
        speed: 1.0,
        sleep: SleepMenu {
            setting: SleepSetting::Off,
            minutes_left: None,
            ..SleepMenu::default()
        },
        ..MenuState::default()
    }
}

#[test]
fn root_rows_and_values_reflect_state_and_hide_audio_when_at_most_one_track() {
    strings::set_language(strings::Lang::It);
    let s1 = sample_state(1, 2);
    let p1 = GearPanel::new(&s1, 500.0, None, false);
    assert_eq!(p1.view, GearPage::Root);
    assert_eq!(p1.items.len(), 3);
    assert_eq!(p1.items[0].label, strings::menu_speed());
    assert_eq!(p1.items[0].value(), Some("Normale"));
    assert_eq!(p1.items[1].label, strings::menu_subtitles());
    assert_eq!(p1.items[1].value(), Some("Disattivati"));
    assert_eq!(
        p1.items[2].label,
        strings::text(strings::Key::MenuSleepTimer)
    );
    assert_eq!(p1.items[2].value(), Some("Spento"));

    let mut s2 = sample_state(2, 2);
    s2.speed = 1.25;
    s2.audio_current = Some(2);
    s2.subtitle_current = Some(12);
    s2.sleep = SleepMenu {
        setting: SleepSetting::Minutes(30),
        minutes_left: Some(18),
        ..SleepMenu::default()
    };
    let p2 = GearPanel::new(&s2, 500.0, None, false);
    assert_eq!(p2.items.len(), 4);
    assert_eq!(p2.items[0].value(), Some("1,25×"));
    assert_eq!(p2.items[1].value(), Some("Sub 2"));
    assert_eq!(p2.items[2].label, strings::menu_audio());
    assert_eq!(p2.items[2].value(), Some("Audio 2"));
    assert_eq!(p2.items[3].value(), Some("18 minuti"));
}

#[test]
fn subpanels_match_existing_choices_and_checked_items() {
    strings::set_language(strings::Lang::En);
    let mut s = sample_state(2, 2);
    s.speed = 1.5;
    s.subtitle_current = Some(11);
    s.secondary = SecondaryMenu {
        current: Some(12),
        original: Some(12),
        ..SecondaryMenu::default()
    };
    let mut p = GearPanel::new(&s, 500.0, None, true);

    // Speed subpanel
    assert_eq!(p.key(GearKey::Right, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Speed);
    assert_eq!(p.items.len(), SPEEDS.len());
    let checked_speed: Vec<_> = p
        .items
        .iter()
        .filter(|it| it.checked() == Some(true))
        .collect();
    assert_eq!(checked_speed.len(), 1);
    assert_eq!(checked_speed[0].label, strings::speed_label(1.5));

    // Back to root, open Subtitles
    assert_eq!(p.key(GearKey::Left, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Root);
    assert_eq!(p.focus, Stop::Item(0));
    p.key(GearKey::Down, &s);
    assert_eq!(p.key(GearKey::Activate, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Subtitles);
    // Off + 2 tracks + Divider + LoadSubtitles + SecondarySubtitles
    assert_eq!(p.items.len(), 6);
    assert_eq!(p.items[0].checked(), Some(false));
    assert_eq!(p.items[1].checked(), Some(true));
    assert!(p.items[3].is_divider());
    assert_eq!(
        p.items[4].kind,
        GearRowKind::Action {
            action: Action::LoadSubtitles,
            kind: lanterna_core::menu::ItemKind::Plain,
            checked: false,
        }
    );
    assert_eq!(p.items[5].page(), Some(GearPage::SecondarySubtitles));
    assert!(p.items[5].enabled);

    // Open SecondarySubtitles
    assert_eq!(p.click(Part::Item(5), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::SecondarySubtitles);
    // Off + Sub 2 (Sub 1 excluded because primary) + Original
    assert_eq!(p.items.len(), 3);
    assert_eq!(p.items[1].checked(), Some(true));

    // Back returns to Subtitles with focus on SecondarySubtitles
    assert_eq!(p.key(GearKey::Back, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Subtitles);
    assert_eq!(p.focus, Stop::Item(5));
}

#[test]
fn navigation_state_machine_and_focus_visibility() {
    strings::set_language(strings::Lang::En);
    let s = sample_state(2, 1);
    let mut p = GearPanel::new(&s, 500.0, None, false);
    assert!(!p.focus_visible);
    assert_eq!(p.focus, Stop::Item(0));

    // Left / Backspace at root do nothing
    assert_eq!(p.key(GearKey::Left, &s), Outcome::None);
    assert_eq!(p.key(GearKey::Back, &s), Outcome::None);
    assert!(p.focus_visible);

    // Up/Down/Tab cycle through root items
    p.key(GearKey::Up, &s);
    assert_eq!(p.focus, Stop::Item(3));
    p.key(GearKey::Tab { backwards: false }, &s);
    assert_eq!(p.focus, Stop::Item(0));
    p.key(GearKey::Tab { backwards: true }, &s);
    assert_eq!(p.focus, Stop::Item(3));

    // Open Sleep subpanel: Tab cycles through Back + sleep options + sleep actions
    assert_eq!(p.key(GearKey::Activate, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Sleep);
    // Stops include Back + 7 ladder + 4 actions = 12
    assert_eq!(p.stops().len(), 12);
    assert_eq!(p.stops()[0], Stop::Back);

    // Esc in subpanel returns to root; Esc at root closes
    assert_eq!(p.key(GearKey::Escape, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Root);
    assert_eq!(p.focus, Stop::Item(3));
    assert_eq!(p.key(GearKey::Escape, &s), Outcome::Close);
}

#[test]
fn picking_choice_returns_action_and_mouse_click_hides_focus_ring() {
    strings::set_language(strings::Lang::En);
    let s = sample_state(2, 1);
    let mut p = GearPanel::new(&s, 500.0, None, true);
    assert_eq!(p.click(Part::Item(0), &s), Outcome::Navigated);
    assert!(!p.focus_visible);
    assert_eq!(p.view, GearPage::Speed);
    let idx = SPEEDS
        .iter()
        .position(|v| (*v - 1.25).abs() < 0.005)
        .unwrap();
    assert_eq!(
        p.click(Part::Item(idx), &s),
        Outcome::Pick(Action::Speed(1.25))
    );
}

#[test]
fn stale_on_file_change_and_refresh_updates_or_falls_back() {
    strings::set_language(strings::Lang::En);
    let t1 = Instant::now();
    let t2 = t1 + std::time::Duration::from_secs(1);
    let mut s = sample_state(2, 2);
    let mut p = GearPanel::new(&s, 500.0, Some(t1), false);
    assert!(!p.is_stale(Some(t1)));
    assert!(p.is_stale(Some(t2)));
    assert!(p.is_stale(None));

    // Unchanged state reports Unchanged
    assert_eq!(p.refresh(&s), RefreshResult::Unchanged);

    // Speed change updates value in place
    s.speed = 2.0;
    assert_eq!(p.refresh(&s), RefreshResult::Updated);
    assert_eq!(p.items[0].value(), Some("2×"));

    // Open Audio subpanel, then audio tracks drop to 1 -> falls back to Root
    p.open_subpanel(GearPage::Audio, &s);
    assert_eq!(p.view, GearPage::Audio);
    s.audio.truncate(1);
    assert_eq!(p.refresh(&s), RefreshResult::StructureChanged);
    assert_eq!(p.view, GearPage::Root);
}

#[test]
fn long_subpanel_clamps_height_and_scrolls_offscreen_items() {
    strings::set_language(strings::Lang::En);
    let s = sample_state(1, 15);
    let mut p = GearPanel::new(&s, 220.0, None, false);
    p.open_subpanel(GearPage::Subtitles, &s);
    assert_eq!(p.height(), 220.0);
    assert!(p.max_scroll() > 0.0);
    assert!(p.visible_item_rect(0).is_some());
    assert!(p.visible_item_rect(14).is_none());

    p.scroll_key(Scroll::End);
    assert_eq!(p.scroll, p.max_scroll());
    assert!(p.visible_item_rect(0).is_none());
    assert!(p.visible_item_rect(14).is_some());
}

#[test]
fn chapters_row_only_appears_with_chapters_and_opens_checked_subpanel() {
    strings::set_language(strings::Lang::It);
    let load = Instant::now();
    let mut s = sample_state(1, 1);
    let p_no_chapters = GearPanel::new(&s, 500.0, Some(load), false);
    assert!(
        !p_no_chapters
            .items
            .iter()
            .any(|it| it.page() == Some(GearPage::Chapters))
    );

    s.chapters = vec![
        ChapterItem {
            title: "Chapter 01".into(),
            start: 0.0,
        },
        ChapterItem {
            title: "  Titoli di testa  ".into(),
            start: 12.0,
        },
        ChapterItem {
            title: "00:05:00".into(),
            start: 300.0,
        },
    ];
    s.chapter_current = Some(0);
    let mut p = GearPanel::new(&s, 500.0, Some(load), true);
    let ch_idx = p
        .items
        .iter()
        .position(|it| it.page() == Some(GearPage::Chapters))
        .expect("Chapters row shown");
    assert_eq!(
        p.items[ch_idx].label,
        strings::text(strings::Key::AccChapters)
    );
    assert_eq!(p.items[ch_idx].value(), Some("Capitolo 1"));

    s.chapter_current = Some(1);
    assert_eq!(p.refresh(&s), RefreshResult::Updated);
    assert_eq!(p.items[ch_idx].value(), Some("Capitolo 2: Titoli di testa"));

    assert_eq!(p.click(Part::Item(ch_idx), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Chapters);
    assert_eq!(p.items.len(), 3);
    assert_eq!(p.items[0].label, "Capitolo 1");
    assert_eq!(p.items[0].checked(), Some(false));
    assert_eq!(p.items[1].label, "Capitolo 2: Titoli di testa");
    assert_eq!(p.items[1].checked(), Some(true));
    assert_eq!(p.items[2].label, "Capitolo 3");
    assert_eq!(p.items[2].checked(), Some(false));

    assert_eq!(
        p.click(Part::Item(2), &s),
        Outcome::Pick(Action::Chapter(2))
    );

    // If chapters vanish while the sub-panel is open, refresh falls back to Root.
    s.chapters.clear();
    assert_eq!(p.refresh(&s), RefreshResult::StructureChanged);
    assert_eq!(p.view, GearPage::Root);
}

#[test]
fn refresh_keeps_the_focused_track_and_cancels_a_replaced_press() {
    let mut state = sample_state(1, 3);
    let mut panel = GearPanel::new(&state, 500.0, None, true);
    panel.open_subpanel(GearPage::Subtitles, &state);
    assert!(panel.focus_stop(Stop::Item(2)));
    let id = panel.item_id(2).unwrap();
    panel.pressed = Some(Part::Item(2));
    state.subtitles.remove(0);
    assert_eq!(panel.refresh(&state), RefreshResult::StructureChanged);
    assert_eq!(panel.focus, Stop::Item(1));
    assert_eq!(panel.item_id(1), Some(id));
    assert_eq!(panel.pressed, None);
    assert_eq!(
        panel.key(GearKey::Right, &state),
        Outcome::Pick(Action::Subtitle(Some(12)))
    );

    panel.pressed = Some(Part::Item(1));
    state.subtitle_current = Some(12);
    assert_eq!(panel.refresh(&state), RefreshResult::Updated);
    assert_eq!(panel.pressed, Some(Part::Item(1)));
}

#[test]
fn viewport_shrink_keeps_the_keyboard_row_visible_and_hittable() {
    let mut state = sample_state(1, 0);
    state.chapters = (0..1000)
        .map(|i| ChapterItem {
            title: format!("Scene {i}"),
            start: i as f64,
        })
        .collect();
    state.chapter_current = Some(900);
    for focus_visible in [false, true] {
        let mut panel = GearPanel::new(&state, 500.0, Some(Instant::now()), focus_visible);
        panel.open_subpanel(GearPage::Chapters, &state);
        panel.set_max_height(150.0);
        assert_eq!(panel.focus, Stop::Item(900));
        let rect = panel.visible_item_rect(900).unwrap();
        let (x, y) = rect.center();
        assert_eq!(panel.hit(x, y), Some(Part::Item(900)));
        assert!(panel.visible_range().contains(&900));
        assert!(panel.visible_range().len() <= 4);
    }
}

#[test]
fn subtitles_row_uses_subtitles_capability() {
    let mut s = sample_state(1, 2);
    s.facts.profile.subtitles = false;
    let p = GearPanel::new(&s, 500.0, None, false);
    assert!(!p.items[1].enabled);
}

#[test]
fn image_gear_panel_shows_only_rotate_360_and_slideshow_interval() {
    strings::set_language(strings::Lang::En);
    let mut s = MenuState {
        facts: MenuFacts {
            has_media: true,
            profile: lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Image),
            ..MenuFacts::default()
        },
        slideshow_interval_secs: 10,
        ..MenuState::default()
    };
    s.rotation = 90;

    let mut p = GearPanel::new(&s, 500.0, None, true);
    let targets: Vec<_> = p.items.iter().filter_map(GearRow::page).collect();
    assert_eq!(
        targets,
        vec![
            GearPage::Rotate,
            GearPage::View360,
            GearPage::SlideshowInterval,
        ]
    );
    assert_eq!(p.items[0].value(), Some("90°"));
    assert_eq!(p.items[1].value(), Some("Automatic"));
    assert_eq!(p.items[2].value(), Some("10 s"));

    // Navigate into Rotate and pick 180°.
    assert_eq!(p.click(Part::Item(0), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Rotate);
    assert_eq!(p.items.len(), 4);
    assert_eq!(p.items[1].checked(), Some(true));
    assert_eq!(
        p.click(Part::Item(2), &s),
        Outcome::Pick(Action::Rotate(180))
    );

    // Navigate back and into SlideshowInterval.
    assert_eq!(p.key(GearKey::Back, &s), Outcome::Navigated);
    assert_eq!(p.click(Part::Item(2), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::SlideshowInterval);
    assert_eq!(p.items.len(), 7);
    assert_eq!(p.items[3].checked(), Some(true));
    assert_eq!(
        p.click(Part::Item(5), &s),
        Outcome::Pick(Action::SlideshowInterval(30))
    );

    // Without 360 support, only Rotate and SlideshowInterval appear.
    s.facts.profile.view360 = false;
    let p_no_360 = GearPanel::new(&s, 500.0, None, false);
    let targets: Vec<_> = p_no_360.items.iter().filter_map(GearRow::page).collect();
    assert_eq!(targets, vec![GearPage::Rotate, GearPage::SlideshowInterval]);
}
