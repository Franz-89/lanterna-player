use super::*;
use crate::strings::Lang;
use lanterna_core::MediaProfile;
use lanterna_core::media::formats::MediaKind;
use lanterna_core::menu::ItemKind;

/// The texts of the popup, as `fill` writes them.
fn texts(entries: &[Entry], out: &mut Vec<String>) {
    for entry in entries {
        match entry {
            Entry::Separator => {}
            Entry::Item {
                label,
                detail,
                keys,
                ..
            } => out.push(entry_text(label, detail.as_deref(), keys)),
            Entry::Submenu {
                label, keys, items, ..
            } => {
                out.push(entry_text(label, None, keys));
                texts(items, out);
            }
        }
    }
}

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

#[test]
fn the_popup_writes_the_keys_and_the_details_at_the_right_edge() {
    strings::set_language(Lang::En);
    let mut s = state(MediaKind::Video);
    s.chapters = vec![ChapterItem {
        title: "Opening".into(),
        start: 65.0,
    }];
    s.cast.devices = vec![CastDeviceItem {
        id: 1,
        name: "Sala".into(),
        model: "LG".into(),
    }];
    let mut all = Vec::new();
    texts(&build(&s), &mut all);
    for (label, right) in [
        ("Repeat", "Ctrl+R"),
        ("Delay: 0 ms", "Shift+G / Shift+H"),
        ("Chapter 1: Opening", "01:05"),
        ("Sala", "LG"),
    ] {
        let text = strings::menu_shortcut(label, right);
        assert!(all.contains(&text), "{text:?} is not in {all:?}");
    }
    assert!(all.contains(&strings::menu_about().to_string()), "no key");
}

/// Every text the core asks for by name is in the catalog: an unknown one would show its name.
#[test]
fn no_text_of_the_menu_is_missing() {
    strings::set_language(Lang::En);
    for id in core::text_ids(Platform::Windows) {
        assert!(strings::text_by_id(id).is_some(), "{id}");
    }
    let mut all = Vec::new();
    for kind in [MediaKind::Video, MediaKind::Audio, MediaKind::Image] {
        texts(&build(&state(kind)), &mut all);
    }
    assert!(all.iter().all(|t| !t.is_empty() && !t.contains('_')));
}

#[test]
fn a_radio_entry_is_told_from_a_check() {
    let menu = build(&state(MediaKind::Video));
    let has = |wanted| {
        menu.iter().any(|e| match e {
            Entry::Submenu { items, .. } => items
                .iter()
                .any(|e| matches!(e, Entry::Item { kind, .. } if *kind == wanted)),
            _ => false,
        })
    };
    assert!(has(ItemKind::Radio) && has(ItemKind::Check) && has(ItemKind::Plain));
}

#[test]
fn an_ampersand_shows_as_one() {
    assert_eq!(menu_text("Tom & Jerry"), "Tom && Jerry");
}

#[test]
fn repeat_and_aspect_have_their_labels() {
    strings::set_language(Lang::En);
    assert_eq!(repeat_label(Repeat::Folder), text_of("repeat_folder"));
    assert_eq!(aspect_label(Aspect::Wide16x9), "16:9");
    assert_eq!(delay_millis(-0.0504), -50);
}

#[test]
fn bar_menu_anchor_sits_above_the_whole_bar() {
    let bar = crate::platform::util::Rect::new(160.0, 624.0, 960.0, 80.0);
    let gear = crate::platform::util::Rect::new(826.0, 32.0, 40.0, 40.0);
    let (ax, ay, excl) = super::super::menu_ui::bar_menu_anchor_rect(bar, gear, 1.0, true);
    assert_eq!(ax, 160 + 826 + 40);
    assert_eq!(ay, 624);
    assert_eq!(excl, bar);

    let chapter = crate::platform::util::Rect::new(260.0, 36.0, 120.0, 32.0);
    let (cx, cy, cexcl) = super::super::menu_ui::bar_menu_anchor_rect(bar, chapter, 1.5, false);
    assert_eq!(cx, (160.0 + 260.0 * 1.5) as i32);
    assert_eq!(cy, 624);
    assert_eq!(cexcl, bar);
}
