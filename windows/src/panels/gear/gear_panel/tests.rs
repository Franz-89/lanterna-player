use super::*;
use crate::menus::menu::{MenuFacts, SleepMenu, TrackItem};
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

fn id_of(panel: &GearPanel, action: &Action) -> Option<i32> {
    let index = panel.items.iter().position(
        |row| matches!(&row.kind, GearRowKind::Action { action: a, .. } if a == action),
    )?;
    panel.item_id(index)
}

#[test]
fn a_row_keeps_its_id_while_its_page_lists_it() {
    let mut state = sample_state(3, 0);
    let mut panel = GearPanel::new(&state, 500.0, None, true);
    panel.open_subpanel(GearPage::Audio, &state);
    let last = Action::Audio(3);
    let id = id_of(&panel, &last).expect("the third track");
    assert_eq!(panel.item_index(id), Some(2));

    // The track before it goes: the row moves up with its ID, and nothing answers to the ID of the lost one.
    let lost = panel.item_id(1).expect("the second track");
    state.audio.remove(1);
    assert_eq!(panel.refresh(&state), RefreshResult::StructureChanged);
    assert_eq!(id_of(&panel, &last), Some(id));
    assert_eq!(panel.item_index(lost), None);
}

#[test]
fn each_page_has_its_own_back_button_and_names_the_rows_that_lead_to_it() {
    let mut state = sample_state(1, 2);
    let mut panel = GearPanel::new(&state, 500.0, None, true);
    assert!(panel.owners.is_empty());
    let root = panel.back_id;
    let row = panel
        .items
        .iter()
        .position(|row| row.page() == Some(GearPage::Subtitles))
        .expect("the subtitles");
    let id = panel.item_id(row);
    assert_eq!(panel.click(Part::Item(row), &state), Outcome::Navigated);
    assert_ne!(panel.back_id, root);
    assert_eq!(
        panel.owners.first().map(|(owner, _)| Some(*owner)),
        Some(id)
    );

    // The value of the row above changes with the page: that alone is a change too.
    state.subtitle_current = Some(11);
    assert_ne!(panel.refresh(&state), RefreshResult::Unchanged);
    assert_eq!(panel.refresh(&state), RefreshResult::Unchanged);

    let outcome = panel.close_subpanel(GearPage::Subtitles, &state);
    assert_eq!((outcome, panel.view), (Outcome::Navigated, GearPage::Root));
    assert_eq!(panel.item_id(row), id, "the same row as before");
}
