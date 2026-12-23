use super::*;
use crate::i18n::{self, Lang};
use lanterna_core::MediaProfile;
use lanterna_core::media::formats::MediaKind;
use lanterna_core::media::sleep::{LADDER, SleepAction};

fn state(kind: MediaKind) -> MenuState {
    MenuState {
        facts: MenuFacts {
            has_media: true,
            profile: MediaProfile::for_kind(kind),
            ..MenuFacts::default()
        },
        ..MenuState::default()
    }
}

fn labels(entries: &[Entry], out: &mut Vec<String>) {
    for entry in entries {
        match entry {
            Entry::Separator => {}
            Entry::Item { label, .. } => out.push(label.clone()),
            Entry::Submenu { label, items, .. } => {
                out.push(label.clone());
                labels(items, out);
            }
        }
    }
}

/// Every text the core asks for by name is in the catalog: an unknown one would show its name.
#[test]
fn no_text_of_the_menu_is_missing() {
    i18n::set_language(Lang::En);
    for id in core::text_ids(Platform::Linux) {
        assert!(i18n::text_named(id).is_some(), "{id}");
    }
    let mut all = Vec::new();
    for kind in [MediaKind::Video, MediaKind::Audio, MediaKind::Image] {
        labels(&build(&state(kind)), &mut all);
    }
    assert!(all.iter().all(|t| !t.is_empty() && !t.contains('_')));
}

/// A choice is the target of a GTK action: its name must lead back to it.
#[test]
fn the_names_of_the_choices_lead_back_to_them() {
    for (choice, _) in core::PROJECTIONS {
        assert_eq!(projection_from_key(projection_key(choice)), Some(choice));
    }
    for aspect in Aspect::ALL {
        assert_eq!(aspect_from_key(aspect.label_id()), Some(aspect));
    }
    for (size, _) in lanterna_core::menu::SUBTITLE_SIZES {
        assert_eq!(subtitle_size_from_key(subtitle_size_key(size)), Some(size));
    }
    for (mode, _) in core::REPEAT_MODES {
        assert_eq!(repeat_from_key(repeat_key(mode)), Some(mode));
    }
    for setting in LADDER {
        assert_eq!(
            sleep_setting_from_key(&sleep_setting_key(setting)),
            Some(setting)
        );
    }
    for action in SleepAction::ALL {
        assert_eq!(
            sleep_action_from_key(sleep_action_key(action)),
            Some(action)
        );
    }
    assert_eq!(projection_from_key("other"), None);
    assert_eq!(aspect_from_key("other"), None);
}

#[test]
fn repeat_and_aspect_have_their_labels() {
    i18n::set_language(Lang::En);
    assert_eq!(repeat_label(Repeat::Folder), text_of("repeat_folder"));
    assert_eq!(aspect_label(Aspect::Wide16x9), "16:9");
    assert_eq!(delay_millis(-0.0504), -50);
}
