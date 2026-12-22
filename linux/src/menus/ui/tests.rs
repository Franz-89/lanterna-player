use super::*;
use crate::i18n::Lang;
use lanterna_core::MediaProfile;
use lanterna_core::input::Mods;
use lanterna_core::media::formats::MediaKind;

const NONE: Mods = Mods {
    primary: false,
    control: false,
    shift: false,
    alt: false,
};

fn chord(mods: Mods, key: Key) -> Chord {
    Chord { mods, key }
}

#[test]
fn a_chord_is_written_in_the_syntax_of_gtk() {
    let ctrl = Mods {
        primary: true,
        ..NONE
    };
    let shift = Mods {
        shift: true,
        ..NONE
    };
    for (chord, text) in [
        (chord(ctrl, Key::Char('p')), "<Control>p"),
        (chord(ctrl, Key::Char(',')), "<Control>comma"),
        (chord(ctrl, Key::Char('+')), "<Control>plus"),
        (chord(shift, Key::Char('x')), "<Shift>x"),
        (chord(NONE, Key::Left), "Left"),
        (chord(NONE, Key::Space), "space"),
    ] {
        assert_eq!(accel(&chord).as_deref(), Some(text));
    }
}

/// Every key the menus name on one entry can be shown as an accelerator.
#[test]
fn every_key_of_the_menu_has_an_accelerator() {
    fn check(entries: &[Entry]) {
        for entry in entries {
            match entry {
                Entry::Item { keys, label, .. } => {
                    assert!(keys.iter().all(|k| accel(k).is_some()), "{label}")
                }
                Entry::Submenu { items, .. } => check(items),
                Entry::Separator => {}
            }
        }
    }
    for kind in [MediaKind::Video, MediaKind::Image] {
        check(&menus::build(&MenuState {
            facts: MenuFacts {
                has_media: true,
                profile: MediaProfile::for_kind(kind),
                ..MenuFacts::default()
            },
            ..MenuState::default()
        }));
    }
}

#[test]
fn a_label_says_what_gtk_cannot_show_beside_it() {
    i18n::set_language(Lang::En);
    let g = chord(NONE, Key::Char('g'));
    let h = chord(NONE, Key::Char('h'));
    assert_eq!(full_label("Delay", None, &[g, h]), "Delay  (G / H)");
    assert_eq!(full_label("Sala", Some("LG"), &[]), "Sala  (LG)");
    assert_eq!(full_label("About", None, &[]), "About");
}
