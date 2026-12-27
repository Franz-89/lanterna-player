use std::path::{Path, PathBuf};
use std::rc::Rc;

use lanterna_core::convert::{
    Choice, Destination, Failure, Format, Group, Kind, Phase, Progress, Quality, Summary, View,
};
use lanterna_core::panels::settings::NoteSetting;

use super::*;
use crate::a11y::{Key, Role, describe};
use crate::controls::layer::Model;
use crate::i18n::{Lang, set_language};
use crate::input::text_of;
use crate::panels::panel::Panel;
use crate::panels::settings::PanelTexts;

/// A panel that needs no screen: its texts take a fixed height.
pub(crate) fn test_panel(phase: Phase, height: f32) -> ConvertPanel {
    let texts = PanelTexts {
        text: text_of,
        note_height: Rc::new(|_, _| 16.0),
        setting: Rc::new(|| NoteSetting {
            language: i18n::language().code(),
            scale: 1.0,
        }),
    };
    let view = View {
        phase,
        groups: vec![Group {
            kind: Kind::Audio,
            count: 2,
            formats: vec![Format::Wav],
            choice: Choice {
                format: Format::Wav,
                quality: Quality::High,
                size: Default::default(),
            },
            waiting: false,
            copied: 0,
        }],
        destination: Destination::Beside,
        warnings: Vec::new(),
        can_start: true,
        ready: true,
        needs_folder: false,
        scanning: false,
    };
    ConvertPanel::new(view, theme::SETTINGS_W, height, texts)
}

fn specs(panel: ConvertPanel) -> Vec<crate::a11y::Spec> {
    let mut m = Model {
        panel_open: true,
        ..Model::default()
    };
    m.panel = Some(Panel::Convert(Box::new(panel)));
    describe(&m, 1280.0, 720.0)
}

#[test]
fn the_formats_are_radio_buttons_and_the_focus_shows_only_with_the_keyboard() {
    set_language(Lang::En);
    let format = Key::ConvertPart(Part::Format(Kind::Audio, 0));
    let found = specs(test_panel(Phase::Choosing, 600.0));
    let choice = found.iter().find(|s| s.key == format).expect("WAV");
    assert_eq!((choice.role, choice.checked), (Role::Radio, Some(true)));
    assert_eq!(found[0].key, Key::Convert);
    assert!(found.iter().all(|s| !s.focused));
    let mut panel = test_panel(Phase::Choosing, 600.0);
    panel.focus_part(Part::Convert);
    let found = specs(panel);
    let focused: Vec<Key> = found.iter().filter(|s| s.focused).map(|s| s.key).collect();
    assert_eq!(focused, [Key::ConvertPart(Part::Convert)]);
}

#[test]
fn the_failed_files_are_the_items_of_a_list() {
    set_language(Lang::En);
    let summary = Summary {
        failed: vec![
            (PathBuf::from("music/a.mp3"), Failure::Missing),
            (PathBuf::from("music/b.mp3"), Failure::Missing),
        ],
        ..Summary::default()
    };
    let found = specs(test_panel(Phase::Done(summary), 600.0));
    let list = found.iter().find(|s| s.key == Key::ConvertList).unwrap();
    assert_eq!(list.role, Role::List);
    assert_eq!(list.name, "Not converted: 2");
    let items: Vec<_> = found
        .iter()
        .filter(|s| s.parent == Some(Key::ConvertList))
        .collect();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|s| s.role == Role::ListItem));
    assert_eq!(items[0].name, "a.mp3, The file is no longer there");
    assert_eq!((items[0].bounds.x, items[0].bounds.y), (0.0, 0.0));
}

#[test]
fn a_running_batch_has_a_progress_bar() {
    set_language(Lang::En);
    let progress = Progress {
        done: 1,
        total: 4,
        share: 0.257,
        current: None,
    };
    let found = specs(test_panel(Phase::Running(progress), 600.0));
    let bar = found.iter().find(|s| s.role == Role::Progress).unwrap();
    assert_eq!(bar.range.as_ref().map(|r| r.now), Some(25.0));
}

#[test]
fn closing_asks_once_and_only_during_a_batch() {
    assert_eq!(close_step(false, false, false), CloseStep::Close);
    assert_eq!(close_step(true, false, false), CloseStep::Ask);
    assert_eq!(close_step(true, false, true), CloseStep::Wait);
    assert_eq!(close_step(true, true, false), CloseStep::Close);
}

#[test]
fn show_in_folder_falls_back_to_what_is_left() {
    let file = Path::new("/a/b/song.wav");
    let there = |p: &Path| p == file;
    assert_eq!(
        reveal_target(file, there, |_| true),
        Some(Reveal::File(file.to_path_buf()))
    );
    assert_eq!(
        reveal_target(file, |_| false, |dir| dir == Path::new("/a")),
        Some(Reveal::Folder(PathBuf::from("/a")))
    );
    assert_eq!(reveal_target(file, |_| false, |_| false), None);
}

#[test]
fn the_picker_offers_all_that_can_be_converted_first() {
    let types = picker_types();
    assert!(types.len() > 1);
    let (all, kinds) = types.split_first().unwrap();
    assert_eq!(
        all.1.len(),
        kinds
            .iter()
            .map(|(_, extensions)| extensions.len())
            .sum::<usize>()
    );
    assert!(all.1.contains(&"flac"));
    assert!(!all.1.contains(&"obj"));
}
