use super::*;
use crate::strings::{Lang, set_language};
use lanterna_core::input::{MacOwner, ROWS};

const COMMAND: KeyMods = KeyMods {
    command: true,
    control: false,
    option: false,
    shift: false,
};

fn typed(value: &str) -> ShortcutKey {
    ShortcutKey::Character {
        value: value.into(),
    }
}

#[test]
fn every_key_of_the_window_crosses_the_bridge() {
    for row in ROWS.iter().filter(|r| r.is_for_window(MacOs)) {
        let chord = KeyChord::from(row.chord);
        for scope in [KeyScope::Timed, KeyScope::Image] {
            if row.scope.matches(scope.into()) {
                let found = command_for_key(chord.key.clone(), chord.mods, scope);
                assert_eq!(found, Some(row.command), "{chord:?} {scope:?}");
            }
        }
    }
}

#[test]
fn a_key_that_types_nothing_or_several_characters_is_nobodys() {
    for value in ["", "ab"] {
        let found = command_for_key(typed(value), KeyMods::default(), KeyScope::Timed);
        assert_eq!(found, None, "{value:?}");
    }
    assert_eq!(
        command_for_key(typed("="), COMMAND, KeyScope::Timed),
        Some(Command::ZoomView(1)),
        "the key of Plus without Shift"
    );
}

#[test]
fn the_menu_bar_keys_belong_to_the_menu_bar() {
    let open = menu_bar_chord(Command::OpenFile).expect("a key equivalent");
    assert_eq!((open.mods, open.key.clone()), (COMMAND, typed("o")));
    assert_eq!(command_for_key(open.key, open.mods, KeyScope::Timed), None);
    assert!(ROWS.iter().any(|r| r.mac == MacOwner::MenuBar));
}

#[test]
fn the_panel_and_the_tooltips_speak_the_language_of_the_interface() {
    set_language(Lang::En);
    let groups = shortcut_groups(false);
    assert_eq!(groups[0].title, "Playback");
    assert_eq!(groups[0].entries[0].spoken, "Space or K: Play / pause");
    let tip = tooltip_key(Command::ToggleSlideshow, KeyScope::Image);
    assert_eq!(tip.as_deref(), Some("Space"));
}
