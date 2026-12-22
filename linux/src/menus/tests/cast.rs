//! The cast list.

use super::*;

fn cast_menu(devices: &[(u64, &str, &str)]) -> CastMenu {
    CastMenu {
        devices: devices
            .iter()
            .map(|(id, name, model)| CastDeviceItem {
                id: *id,
                name: (*name).into(),
                model: (*model).into(),
            })
            .collect(),
        ..CastMenu::default()
    }
}

#[test]
fn the_cast_list_shows_tvs_with_their_model_then_the_search() {
    let entries = build_cast(&cast_menu(&[
        (7, "Salotto", "OLED55C31LA"),
        (9, "Camera", ""),
    ]));
    assert_eq!(entries.len(), 4);
    let Entry::Item {
        action: Action::CastTo(7),
        label,
        enabled: true,
        ..
    } = &entries[0]
    else {
        panic!("{:?}", entries[0])
    };
    assert_eq!(label, "Salotto \u{b7} OLED55C31LA");
    assert!(
        matches!(&entries[1], Entry::Item { action: Action::CastTo(9), label, .. } if label == "Camera")
    );
    assert_eq!(entries[2], Entry::Separator);
    assert!(matches!(
        &entries[3],
        Entry::Item {
            action: Action::CastSearch,
            enabled: true,
            ..
        }
    ));
}

#[test]
fn the_cast_list_says_when_nothing_was_found_or_it_is_searching() {
    let mut c = cast_menu(&[]);
    let entries = build_cast(&c);
    assert!(
        matches!(&entries[0], Entry::Item { enabled: false, label, .. } if label == i18n::text(i18n::Key::MenuCastNone))
    );
    c.searching = true;
    assert!(
        matches!(build_cast(&c).last(), Some(Entry::Item { action: Action::CastSearch, enabled: false, label, .. }) if label == i18n::text(i18n::Key::MenuCastSearching))
    );
}

#[test]
fn while_casting_the_list_offers_to_stop() {
    let mut c = cast_menu(&[(1, "TV", "")]);
    c.casting = true;
    let entries = build_cast(&c);
    assert!(matches!(
        &entries[0],
        Entry::Item {
            action: Action::CastStop,
            enabled: true,
            ..
        }
    ));
    assert!(!entries.iter().any(|e| matches!(
        e,
        Entry::Item {
            action: Action::CastTo(_),
            ..
        }
    )));
}

#[test]
fn the_context_menu_has_the_cast_list_after_picture_in_picture() {
    let mut s = state();
    s.cast = cast_menu(&[(1, "TV", "")]);
    let entries = build(&s);
    assert!(matches!(
        &entries[5],
        Entry::Item {
            action: Action::TogglePip,
            ..
        }
    ));
    let Entry::Submenu {
        enabled: true,
        items,
        ..
    } = &entries[6]
    else {
        panic!("{:?}", entries[6])
    };
    assert!(matches!(
        &items[0],
        Entry::Item {
            action: Action::CastTo(1),
            ..
        }
    ));
}
