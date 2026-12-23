use super::*;
use crate::media::commands::SPEEDS;
use crate::media::sleep::{SleepAction, SleepSetting};
use crate::menu::{ChapterItem, MenuFacts, TrackItem};
use crate::panels::tests::{set_language, t};

fn gear(
    state: &MenuState,
    max_height: f32,
    load: Option<u32>,
    focus_visible: bool,
) -> GearPanel<u32> {
    GearPanel::new(Platform::Linux, t, state, max_height, load, focus_visible)
}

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
        ..MenuState::default()
    }
}

#[test]
fn root_rows_and_values_reflect_state_and_hide_audio_when_at_most_one_track() {
    set_language("it");
    let s1 = sample_state(1, 2);
    let p1 = gear(&s1, 500.0, None, false);
    assert_eq!(p1.view, GearPage::Root);
    // Speed, subtitles and the sleep timer: no audio row.
    assert_eq!(p1.items.len(), 3);
    assert_eq!(p1.items[0].label, t("menu_speed"));
    assert_eq!(p1.items[0].value(), Some("Normale"));
    assert_eq!(p1.items[1].label, t("menu_subtitles"));
    assert_eq!(p1.items[1].value(), Some("Disattivati"));

    let mut s2 = sample_state(2, 2);
    s2.speed = 1.25;
    s2.audio_current = Some(2);
    s2.subtitle_current = Some(12);
    let p2 = gear(&s2, 500.0, None, false);
    assert_eq!(p2.items.len(), 4);
    assert_eq!(p2.items[0].value(), Some("1,25×"));
    assert_eq!(p2.items[1].value(), Some("Sub 2"));
    assert_eq!(p2.items[2].label, t("menu_audio"));
    assert_eq!(p2.items[2].value(), Some("Audio 2"));
    assert_eq!(p2.items[3].label, t("menu_sleep_timer"));
    assert_eq!(p2.items[3].page(), Some(GearPage::Sleep));
}

#[test]
fn subpanels_match_existing_choices_and_checked_items() {
    set_language("en");
    let mut s = sample_state(2, 2);
    s.speed = 1.5;
    s.subtitle_current = Some(11);
    let mut p = gear(&s, 500.0, None, true);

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
    assert_eq!(checked_speed[0].label, "1.5×");

    // Back to root, open Subtitles
    assert_eq!(p.key(GearKey::Left, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Root);
    assert_eq!(p.focus, Stop::Item(0));
    p.key(GearKey::Down, &s);
    assert_eq!(p.key(GearKey::Activate, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Subtitles);
    // Off + 2 tracks + Divider + LoadSubtitles + Second subtitle
    assert_eq!(p.items.len(), 6);
    assert_eq!(p.items[0].checked(), Some(false));
    assert_eq!(p.items[1].checked(), Some(true));
    assert!(p.items[3].is_divider());
    assert_eq!(
        p.items[4].kind,
        GearRowKind::Action {
            action: Action::LoadSubtitles,
            kind: crate::menu::ItemKind::Plain,
            checked: false,
        }
    );

    // The second subtitle opens a page of the other tracks, without an icon on its row.
    assert_eq!(p.items[5].page(), Some(GearPage::SecondarySubtitles));
    assert!(matches!(
        p.items[5].kind,
        GearRowKind::Page {
            target: GearPage::SecondarySubtitles,
            ..
        }
    ));
    p.focus_stop(Stop::Item(5));
    assert_eq!(p.key(GearKey::Activate, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::SecondarySubtitles);
    // Off and the track that is not the primary one.
    assert_eq!(p.items.len(), 2);
    assert_eq!(p.items[0].checked(), Some(true));
    assert_eq!(p.key(GearKey::Back, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Subtitles);
    assert_eq!(p.focus, Stop::Item(5));

    // Back returns to the root with the focus on Subtitles.
    assert_eq!(p.key(GearKey::Back, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Root);
    assert_eq!(p.focus, Stop::Item(1));
}

#[test]
fn navigation_state_machine_and_focus_visibility() {
    set_language("en");
    let s = sample_state(2, 1);
    let mut p = gear(&s, 500.0, None, false);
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
    p.key(GearKey::Up, &s);
    assert_eq!(p.focus, Stop::Item(2));

    // Open the Audio sub-page: Tab cycles through Back and the two tracks.
    assert_eq!(p.key(GearKey::Activate, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Audio);
    assert_eq!(p.stops().len(), 3);
    assert_eq!(p.stops()[0], Stop::Back);

    // Esc in a sub-page returns to root; Esc at root closes
    assert_eq!(p.key(GearKey::Escape, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Root);
    assert_eq!(p.focus, Stop::Item(2));
    assert_eq!(p.key(GearKey::Escape, &s), Outcome::Close);
}

#[test]
fn picking_choice_returns_action_and_mouse_click_hides_focus_ring() {
    set_language("en");
    let s = sample_state(2, 1);
    let mut p = gear(&s, 500.0, None, true);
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
    set_language("en");
    let mut s = sample_state(2, 2);
    let mut p = gear(&s, 500.0, Some(1), false);
    assert!(!p.is_stale(Some(1)));
    assert!(p.is_stale(Some(2)));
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
    set_language("en");
    let s = sample_state(1, 15);
    let mut p = gear(&s, 220.0, None, false);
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
    set_language("it");
    let load = 7;
    let mut s = sample_state(1, 1);
    let p_no_chapters = gear(&s, 500.0, Some(load), false);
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
    let mut p = gear(&s, 500.0, Some(load), true);
    let ch_idx = p
        .items
        .iter()
        .position(|it| it.page() == Some(GearPage::Chapters))
        .expect("Chapters row shown");
    assert_eq!(p.items[ch_idx].label, t("acc_chapters"));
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

    // If chapters vanish while the sub-page is open, refresh falls back to Root.
    s.chapters.clear();
    assert_eq!(p.refresh(&s), RefreshResult::StructureChanged);
    assert_eq!(p.view, GearPage::Root);
}

#[test]
fn chapters_are_greyed_out_while_casting() {
    set_language("en");
    let mut s = sample_state(1, 1);
    s.chapters = vec![
        ChapterItem {
            title: "Intro".into(),
            start: 0.0,
        },
        ChapterItem {
            title: "Main".into(),
            start: 30.0,
        },
    ];
    s.facts.casting = true;
    let p = gear(&s, 500.0, Some(1), false);
    let row = p
        .items
        .iter()
        .find(|it| it.page() == Some(GearPage::Chapters))
        .unwrap();
    assert!(!row.enabled);
    assert!(!row.is_interactive());
}

#[test]
fn refresh_keeps_the_focused_track_and_cancels_a_replaced_press() {
    let mut state = sample_state(1, 3);
    let mut panel = gear(&state, 500.0, None, true);
    panel.open_subpanel(GearPage::Subtitles, &state);
    assert!(panel.focus_stop(Stop::Item(2)));
    let key = panel.items[2].key();
    panel.pressed = Some(Part::Item(2));
    state.subtitles.remove(0);
    assert_eq!(panel.refresh(&state), RefreshResult::StructureChanged);
    assert_eq!(panel.focus, Stop::Item(1));
    assert_eq!(panel.items[1].key(), key);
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
        let mut panel = gear(&state, 500.0, Some(1), focus_visible);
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
fn the_sleep_page_lists_the_choices_and_picks_one() {
    set_language("en");
    let mut s = sample_state(2, 1);
    s.sleep = crate::menu::SleepMenu {
        setting: SleepSetting::Minutes(30),
        minutes_left: Some(12),
        can_suspend: true,
        can_shutdown: false,
        ..Default::default()
    };
    let mut p = gear(&s, 500.0, None, true);
    let row = p
        .items
        .iter()
        .position(|it| it.page() == Some(GearPage::Sleep))
        .expect("sleep row");
    assert_eq!(p.items[row].value(), Some("12 minutes"));
    p.open_subpanel(GearPage::Sleep, &s);
    assert_eq!(p.view, GearPage::Sleep);
    assert_eq!(p.title.as_deref(), Some(t("menu_sleep_timer")));
    let choices: Vec<&Action> = p
        .items
        .iter()
        .filter_map(|it| match &it.kind {
            GearRowKind::Action { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    // Seven times, then pause, close and suspend (the PC cannot shut down).
    assert_eq!(choices.len(), 10);
    assert!(!choices.contains(&&Action::SleepAction(SleepAction::Shutdown)));
    let checked: Vec<&Action> = p
        .items
        .iter()
        .filter_map(|it| match &it.kind {
            GearRowKind::Action {
                action,
                checked: true,
                ..
            } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        checked,
        [
            &Action::SleepSetting(SleepSetting::Minutes(30)),
            &Action::SleepAction(SleepAction::Pause)
        ]
    );
    let end_file = p
        .items
        .iter()
        .position(|it| {
            matches!(
                it.kind,
                GearRowKind::Action {
                    action: Action::SleepSetting(SleepSetting::EndOfFile),
                    ..
                }
            )
        })
        .unwrap();
    p.focus_stop(Stop::Item(end_file));
    assert_eq!(
        p.key(GearKey::Activate, &s),
        Outcome::Pick(Action::SleepSetting(SleepSetting::EndOfFile))
    );
    // Esc goes back to the root page.
    assert_eq!(p.key(GearKey::Escape, &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Root);
}

fn picture_state() -> MenuState {
    MenuState {
        facts: MenuFacts {
            has_media: true,
            profile: crate::MediaProfile::for_kind(crate::MediaKind::Image),
            ..MenuFacts::default()
        },
        slideshow_interval_secs: 10,
        rotation: 90,
        ..MenuState::default()
    }
}

#[test]
fn a_picture_gear_shows_only_rotate_360_and_the_slideshow_interval() {
    set_language("en");
    let mut s = picture_state();
    let mut p = gear(&s, 500.0, None, true);
    let targets: Vec<_> = p.items.iter().filter_map(GearRow::page).collect();
    assert_eq!(
        targets,
        [
            GearPage::Rotate,
            GearPage::View360,
            GearPage::SlideshowInterval
        ]
    );
    assert_eq!(p.items.len(), 3);
    assert_eq!(p.items[0].value(), Some("90\u{b0}"));
    assert_eq!(p.items[1].value(), Some("Automatic"));
    assert_eq!(p.items[2].value(), Some("10 s"));

    // Into Rotate, and pick 180 degrees.
    assert_eq!(p.click(Part::Item(0), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::Rotate);
    assert_eq!(p.items.len(), 4);
    assert_eq!(p.items[1].checked(), Some(true));
    assert_eq!(
        p.click(Part::Item(2), &s),
        Outcome::Pick(Action::Rotate(180))
    );

    // Back, and into the interval: the current one is checked.
    assert_eq!(p.key(GearKey::Back, &s), Outcome::Navigated);
    assert_eq!(p.click(Part::Item(2), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::SlideshowInterval);
    assert_eq!(p.items.len(), 7);
    assert_eq!(p.items[3].checked(), Some(true));
    assert_eq!(
        p.click(Part::Item(5), &s),
        Outcome::Pick(Action::SlideshowInterval(30))
    );

    // A kind without a 360 view has no such row.
    s.facts.profile.view360 = false;
    let p = gear(&s, 500.0, None, false);
    let targets: Vec<_> = p.items.iter().filter_map(GearRow::page).collect();
    assert_eq!(targets, [GearPage::Rotate, GearPage::SlideshowInterval]);
}

#[test]
fn a_picture_interval_off_the_list_is_shown_and_kept_in_order() {
    set_language("en");
    let mut s = picture_state();
    s.slideshow_interval_secs = 15;
    let mut p = gear(&s, 500.0, None, false);
    assert_eq!(p.items[2].value(), Some("15 s"));
    assert_eq!(p.click(Part::Item(2), &s), Outcome::Navigated);
    let labels: Vec<_> = p.items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(
        labels,
        ["2 s", "3 s", "5 s", "10 s", "15 s", "20 s", "30 s", "60 s"]
    );
    assert_eq!(p.items[4].checked(), Some(true));
}

#[test]
fn the_360_page_of_a_picture_offers_the_modes_and_resets_a_sphere() {
    set_language("en");
    let mut s = picture_state();
    let mut p = gear(&s, 500.0, None, false);
    assert_eq!(p.click(Part::Item(1), &s), Outcome::Navigated);
    assert_eq!(p.view, GearPage::View360);
    // Four modes, no reset while it is flat.
    assert_eq!(p.items.len(), 4);
    assert_eq!(p.items[0].checked(), Some(true));
    assert_eq!(
        p.click(Part::Item(3), &s),
        Outcome::Pick(Action::Projection(Some(crate::ProjectionOverride::Flat)))
    );
    s.facts.is_360 = true;
    let p = {
        let mut p = gear(&s, 500.0, None, false);
        p.click(Part::Item(1), &s);
        p
    };
    assert_eq!(p.items.len(), 6);
    assert!(p.items[4].is_divider());
}

#[test]
fn the_panel_sits_above_the_bar_and_keeps_to_the_window() {
    // A bar 960 wide centred in a 1280 x 720 window, 76 from the bottom edge.
    let bar = Rect::new(160.0, 600.0, 960.0, 60.0);
    let at = gear_rect(1280.0, bar, 0.0, 200.0);
    assert_eq!(at.w, GEAR_W);
    assert_eq!(at.right(), bar.right());
    assert_eq!(at.bottom(), bar.y - GEAR_GAP);
    // A narrow window: the bar's right edge is past what fits, the panel stays inside the inset.
    let narrow = gear_rect(400.0, Rect::new(0.0, 600.0, 400.0, 60.0), 0.0, 200.0);
    assert_eq!(narrow.right(), 400.0 - SETTINGS_INSET);
    // The smallest window is as wide as the panel: the panel gives up the insets.
    let least = gear_rect(320.0, Rect::new(32.0, 104.0, 256.0, 60.0), 0.0, 80.0);
    assert_eq!(
        (least.x, least.right()),
        (SETTINGS_INSET, 320.0 - SETTINGS_INSET)
    );
    assert_eq!(gear_width(320.0 + 2.0 * SETTINGS_INSET), GEAR_W);
    // Never taller than 70% of the window, nor than the room above the bar.
    assert_eq!(gear_max_height(720.0, 600.0, 0.0), 504.0);
    assert_eq!(
        gear_max_height(720.0, 200.0, 0.0),
        200.0 - GEAR_GAP - SETTINGS_INSET
    );
}

#[test]
fn the_rows_follow_the_width_of_the_panel() {
    let s = sample_state(2, 1);
    let mut p = gear(&s, 500.0, None, false);
    assert_eq!(p.item_rect(0).right(), GEAR_W - GEAR_PAD);
    p.width = gear_width(320.0);
    assert_eq!(p.item_rect(0).right(), 296.0 - GEAR_PAD);
    assert_eq!(p.hit(292.0, p.item_rect(0).y + 1.0), None);
    p.open_subpanel(GearPage::Speed, &s);
    assert_eq!(p.back_rect().unwrap().right(), 296.0 - GEAR_PAD);
}

fn model_state() -> MenuState {
    use crate::model3d::{ModelLayer, ModelLayers};
    let mut s = picture_state();
    s.facts.profile = crate::media::profile::MediaProfile::MODEL;
    s.facts.model = Some(crate::ModelViewState {
        wireframe: false,
        auto_rotate: false,
        layers: ModelLayers::only(ModelLayer::Color),
        available: ModelLayers::only(ModelLayer::Color).with(ModelLayer::Glow),
        triangles: true,
    });
    s
}

#[test]
fn a_model_gear_lists_its_layers_and_a_pick_switches_without_closing() {
    use crate::model3d::{ModelLayer, ModelLayers};
    let mut s = model_state();
    let mut p = gear(&s, 500.0, Some(1), false);
    assert_eq!(p.view, GearPage::Root);
    let rows: Vec<_> = p
        .items
        .iter()
        .map(|r| (r.label.as_str(), r.checked()))
        .collect();
    assert_eq!(
        rows,
        [
            (t("model_layer_color"), Some(true)),
            (t("model_layer_glow"), Some(false))
        ]
    );
    // The second row: the click gives a switch, and the panel is still there with the focus kept.
    let outcome = p.click(Part::Item(1), &s);
    assert_eq!(
        outcome,
        Outcome::Switch(Action::ToggleModelLayer(ModelLayer::Glow))
    );
    assert_eq!(p.focus, Stop::Item(1));
    s.facts.model = s.facts.model.map(|m| crate::ModelViewState {
        layers: ModelLayers::ALL,
        ..m
    });
    assert_eq!(p.refresh(&s), RefreshResult::Updated);
    assert_eq!(p.items[1].checked(), Some(true));
    assert_eq!(p.focus, Stop::Item(1), "the focus stays on the row");
    // The keyboard does the same, and a radio of another page still picks and closes.
    p.focus_stop(Stop::Item(0));
    assert_eq!(
        p.key(GearKey::Activate, &s),
        Outcome::Switch(Action::ToggleModelLayer(ModelLayer::Color))
    );
    let mut video = gear(&sample_state(2, 0), 500.0, None, false);
    video.open_subpanel(GearPage::Speed, &sample_state(2, 0));
    assert!(matches!(
        video.click(Part::Item(0), &sample_state(2, 0)),
        Outcome::Pick(_)
    ));
    // A file with other layers is another panel: the old one is stale.
    assert!(p.is_stale(Some(2)));
}
