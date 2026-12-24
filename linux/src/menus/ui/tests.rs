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

/// GTK takes one underscore for the mark of a mnemonic and hides it.
#[test]
fn an_underscore_in_a_name_is_shown() {
    let track = Entry::Item {
        action: Action::Audio(1),
        label: "my_track".into(),
        detail: None,
        keys: Vec::new(),
        kind: ItemKind::Radio,
        checked: true,
        enabled: true,
    };
    let list = Entry::Submenu {
        label: "a_b".into(),
        keys: Vec::new(),
        enabled: true,
        items: vec![track],
    };
    let label = |menu: &gio::MenuModel| {
        menu.item_attribute_value(0, "label", None)
            .and_then(|label| label.get::<String>())
    };
    let section = fill(&[list]).item_link(0, "section").unwrap();
    assert_eq!(label(&section).as_deref(), Some("a__b"));
    let inner = section.item_link(0, "submenu").unwrap();
    let inner = inner.item_link(0, "section").unwrap();
    assert_eq!(label(&inner).as_deref(), Some("my__track"));
}

/// The menu of a model that has layers: one check entry for each, and each runs its own GTK action.
#[test]
fn each_layer_of_a_model_has_its_own_check_action_and_key() {
    use lanterna_core::ModelViewState;
    use lanterna_core::model3d::{ModelLayer, ModelLayers};
    let names: Vec<_> = ModelLayer::ALL
        .map(|layer| route(&Action::ToggleModelLayer(layer)).0)
        .into();
    assert!(names.iter().all(|n| n.starts_with("player.model-layer-")));
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ModelLayer::ALL.len());

    let entries = menus::build(&MenuState {
        facts: MenuFacts {
            has_media: true,
            profile: MediaProfile::for_kind(MediaKind::Model),
            model: Some(ModelViewState {
                triangles: true,
                wireframe: false,
                auto_rotate: false,
                layers: ModelLayers::only(ModelLayer::Color),
                available: ModelLayers::only(ModelLayer::Color).with(ModelLayer::Glow),
            }),
            ..MenuFacts::default()
        },
        ..MenuState::default()
    });
    let mut boxes = Vec::new();
    checks(&entries, &mut boxes);
    let layers: Vec<_> = boxes
        .iter()
        .filter(|(name, ..)| name.starts_with("model-layer-"))
        .map(|(name, checked, _)| (*name, *checked))
        .collect();
    assert_eq!(
        layers,
        [("model-layer-color", true), ("model-layer-glow", false)]
    );
    // The keys of the entries are shown as accelerators.
    fn keys_ok(entries: &[Entry]) -> bool {
        entries.iter().all(|entry| match entry {
            Entry::Item { keys, .. } => keys.iter().all(|k| accel(k).is_some()),
            Entry::Submenu { items, .. } => keys_ok(items),
            Entry::Separator => true,
        })
    }
    assert!(keys_ok(&entries));
}
