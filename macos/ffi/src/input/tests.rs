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

fn model_situation(layers: &[ModelLayer]) -> CommandSituation {
    CommandSituation {
        has_media: true,
        profile: lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Model).into(),
        is360: false,
        paused: false,
        casting: false,
        model_layers: layers.to_vec(),
    }
}

#[test]
fn the_digits_toggle_the_layers_of_a_model_and_only_those_the_file_has() {
    for (digit, layer) in ["1", "2", "3", "4", "5"].into_iter().zip([
        ModelLayer::Color,
        ModelLayer::Relief,
        ModelLayer::Metal,
        ModelLayer::Glow,
        ModelLayer::Shadows,
    ]) {
        let key = command_for_key(typed(digit), KeyMods::default(), KeyScope::Model);
        assert_eq!(key, Some(Command::ToggleModelLayer(layer)), "{digit}");
        let toggle = Command::ToggleModelLayer(layer);
        assert_eq!(
            resolve_command(toggle, model_situation(&[layer])),
            Some(toggle)
        );
        assert_eq!(resolve_command(toggle, model_situation(&[])), None);
    }
    // A video has no layers whatever the situation says.
    let mut video = model_situation(&ModelLayer::ALL);
    video.profile = lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Video).into();
    assert_eq!(
        resolve_command(Command::ToggleModelLayer(ModelLayer::Color), video),
        None
    );
}
