use super::*;
use crate::controls::model::BarView;
use crate::input::text_of;
use crate::panels::about::{AboutPanel, Component};
use crate::panels::settings::{PanelKind, Row, RowId, test_panel};
use crate::view360::orient_sphere::OrientView;
use lanterna_core::controls::BarFacts;

fn playing() -> Model {
    let mut m = Model {
        wanted: true,
        empty: false,
        ..Model::default()
    };
    m.bar.set_width(960.0);
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            paused: false,
            has_duration: true,
            ..BarFacts::default()
        },
        position: 83.0,
        duration: 600.0,
        volume: 40.0,
        ..BarView::default()
    });
    m
}

fn now_of(s: &Spec) -> Option<f64> {
    s.range.as_ref().map(|r| r.now)
}

fn find(specs: &[Spec], key: Key) -> &Spec {
    specs
        .iter()
        .find(|s| s.key == key)
        .unwrap_or_else(|| panic!("{key:?} not exposed"))
}

#[test]
fn nothing_is_exposed_without_a_file() {
    assert!(describe(&Model::default(), 1280.0, 720.0).is_empty());
}

#[test]
fn bar_controls_have_the_windows_names_roles_and_values() {
    let mut m = playing();
    let specs = describe(&m, 1280.0, 720.0);
    let table: Vec<(WidgetId, Role, &str)> = vec![
        (WidgetId::Previous, Role::Button, text_of("acc_previous")),
        (WidgetId::PlayPause, Role::Button, text_of("acc_pause")),
        (WidgetId::Next, Role::Button, text_of("acc_next")),
        (WidgetId::Mute, Role::Button, text_of("acc_mute")),
        // Closed, but still there for a screen reader.
        (WidgetId::Volume, Role::Slider, text_of("acc_volume")),
        (WidgetId::Elapsed, Role::Button, "Tempo trascorso: 1:23"),
        (WidgetId::Seek, Role::Slider, text_of("acc_seek")),
        (WidgetId::Total, Role::Button, "Durata: 10:00"),
        (
            WidgetId::Subtitles,
            Role::Button,
            text_of("subtitles_unavailable"),
        ),
        (WidgetId::Settings, Role::Button, i18n::settings_title()),
        (WidgetId::Pip, Role::Button, text_of("picture_in_picture")),
        (
            WidgetId::Fullscreen,
            Role::Button,
            text_of("acc_fullscreen"),
        ),
    ];
    assert_eq!(
        specs.len(),
        table.len(),
        "the restore and close buttons are not part of the full bar"
    );
    for (s, (id, role, name)) in specs.iter().zip(&table) {
        assert_eq!(
            (s.key, s.role, s.name.as_str(), s.parent),
            (Key::Bar(*id), *role, *name, None)
        );
    }
    let seek = find(&specs, Key::Bar(WidgetId::Seek))
        .range
        .clone()
        .unwrap();
    assert_eq!((seek.min, seek.max, seek.now), (0.0, 600.0, 83.0));
    assert_eq!(seek.text.as_deref(), Some("01:23 di 10:00"));
    let volume = find(&specs, Key::Bar(WidgetId::Volume))
        .range
        .clone()
        .unwrap();
    assert_eq!(
        (volume.min, volume.max, volume.now, volume.text),
        (0.0, 130.0, 40.0, None)
    );
    assert!(
        find(&specs, Key::Bar(WidgetId::Elapsed)).focusable,
        "the elapsed time is a button: it toggles the remaining time"
    );
    assert!(
        !find(&specs, Key::Bar(WidgetId::Previous)).enabled,
        "no previous file"
    );

    // Paused, muted, full screen: the names say what a press does.
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            paused: true,
            muted: true,
            fullscreen: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 600.0,
        volume: 40.0,
        ..BarView::default()
    });
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::PlayPause)).name,
        text_of("acc_play")
    );
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::Mute)).name,
        text_of("acc_unmute")
    );
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::Fullscreen)).name,
        text_of("acc_windowed")
    );
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::Volume))
            .range
            .as_ref()
            .unwrap()
            .now,
        0.0,
        "muted reads 0"
    );
}

#[test]
fn a_playing_seek_bar_holds_its_value_between_seeks() {
    let mut m = playing();
    m.bar.widget_mut(WidgetId::Seek).unwrap().focused = true;
    let first = describe(&m, 1280.0, 720.0);
    let seek = |specs: &[Spec]| find(specs, Key::Bar(WidgetId::Seek)).clone();
    let at = |m: &mut Model, position: f64, paused: bool| {
        m.bar.apply_view(&BarView {
            facts: BarFacts {
                has_media: true,
                paused,
                has_duration: true,
                ..BarFacts::default()
            },
            position,
            duration: 600.0,
            volume: 40.0,
            ..BarView::default()
        });
        seek(&describe(m, 1280.0, 720.0))
    };
    let s0 = seek(&first);
    assert!(s0.ticking);
    assert_eq!(s0.range.as_ref().unwrap().now, 83.0);
    let s1 = at(&mut m, 84.4, false);
    assert_eq!(s1.range.as_ref().unwrap().now, 84.0, "whole seconds");
    assert!(
        holds_value(now_of(&s0), &s1, true),
        "playback goes on quietly"
    );
    assert!(
        !holds_value(now_of(&s0), &s1, false),
        "elsewhere it follows playback"
    );
    let s2 = at(&mut m, 89.4, false);
    assert!(
        !holds_value(now_of(&s1), &s2, true),
        "a 5 s seek is announced"
    );
    let s3 = at(&mut m, 80.0, false);
    assert!(!holds_value(now_of(&s2), &s3, true), "so is a step back");
    let s4 = at(&mut m, 81.2, true);
    assert!(
        !holds_value(now_of(&s3), &s4, true),
        "paused, every change is given"
    );
    assert!(!holds_value(None, &s4, true), "the first value is given");
    let volume = find(&describe(&m, 1280.0, 720.0), Key::Bar(WidgetId::Volume)).clone();
    assert!(
        !holds_value(now_of(&volume), &volume, true),
        "only the seek bar ticks"
    );
}

#[test]
fn bounds_follow_the_drawn_bar() {
    let m = playing();
    let specs = describe(&m, 1280.0, 720.0);
    let bar = m.bar_rect(1280.0, 720.0);
    let play = m.bar.widget(WidgetId::PlayPause).unwrap().rect;
    let b = find(&specs, Key::Bar(WidgetId::PlayPause)).bounds;
    assert_eq!(
        (b.x, b.y, b.w, b.h),
        (bar.x + play.x, bar.y + play.y, play.w, play.h)
    );
}

#[test]
fn the_focus_ring_is_the_focused_control_unless_a_panel_has_the_keyboard() {
    let mut m = playing();
    m.bar.widget_mut(WidgetId::Volume).unwrap().focused = true;
    let focused: Vec<Key> = describe(&m, 1280.0, 720.0)
        .iter()
        .filter(|s| s.focused)
        .map(|s| s.key)
        .collect();
    assert_eq!(focused, vec![Key::Bar(WidgetId::Volume)]);
    m.panel = Some(Panel::Settings(test_panel(
        PanelKind::Settings,
        Vec::new(),
        600.0,
    )));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    assert!(!find(&specs, Key::Bar(WidgetId::Volume)).focused);
}

#[test]
fn pip_bar_has_restore_play_and_close() {
    let mut m = playing();
    m.pip = true;
    m.bar.set_pip(true);
    let specs = describe(&m, 320.0, 180.0);
    let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
    // In the order of the bar's widgets, as on Windows (and as Tab goes).
    assert_eq!(
        names,
        vec![
            text_of("pip_restore"),
            text_of("acc_pause"),
            text_of("pip_close")
        ]
    );
    assert!(specs.iter().all(|s| s.role == Role::Button));
}

#[test]
fn the_audio_window_names_its_title_details_and_player_controls() {
    let mut m = playing();
    m.audio = Some(crate::controls::layer::AudioView {
        compact: true,
        top: 47.0,
        title: "Song".into(),
        details: "Artist \u{b7} Album".into(),
        cover: None,
        panel: false,
    });
    m.bar
        .set_bar(lanterna_core::media::profile::BarSet::Compact);
    m.bar.set_width(264.0);
    let specs = describe(&m, 440.0, 207.0);
    let title = find(&specs, Key::AudioTitle);
    assert_eq!((title.role, title.name.as_str()), (Role::Label, "Song"));
    let details = find(&specs, Key::AudioDetails);
    assert_eq!(details.name, "Artist \u{b7} Album");
    // Below the header bar, left of the bar.
    let bar = m.bar_rect(440.0, 207.0);
    assert!(title.bounds.y >= 47.0 && details.bounds.bottom() <= bar.y);
    assert!(title.bounds.right() <= 440.0);
    assert!(
        specs
            .iter()
            .all(|s| s.key != Key::Bar(WidgetId::Fullscreen))
    );
    assert!(specs.iter().any(|s| s.key == Key::Bar(WidgetId::Volume)));
}

#[test]
fn orient_sphere_is_a_reset_button_with_the_heading() {
    let mut m = playing();
    m.orient = Some(OrientView {
        yaw: -90.0,
        pitch: 0.0,
        roll: 0.0,
        fov: 100.0,
    });
    let specs = describe(&m, 1280.0, 720.0);
    let c = find(&specs, Key::Orient);
    assert_eq!(
        (c.role, c.name.as_str()),
        (Role::Button, i18n::reset_view())
    );
    assert_eq!(
        c.description.as_deref(),
        Some("Direzione 270\u{b0}, campo visivo 100\u{b0}")
    );
    let value = c.range.clone().unwrap();
    assert_eq!(
        (value.now, value.text.as_deref()),
        (270.0, Some("Direzione 270\u{b0}"))
    );
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            id: RowId::AudioLanguage,
            detail: None,
            label: "Lingua audio",
            hint: None,
            control: Control::Stepper {
                options: vec!["Italiano".into(), "Inglese".into()],
                selected: 1,
            },
        },
        Row {
            id: RowId::SubtitleMode,
            detail: None,
            label: "Sottotitoli",
            hint: None,
            control: Control::Segmented {
                options: vec!["Auto".into(), "Sempre".into(), "Mai".into()],
                selected: 2,
                disabled: Vec::new(),
                stored: None,
            },
        },
        Row {
            id: RowId::RememberPosition,
            detail: None,
            label: "Riprendi",
            hint: Some("Dal punto lasciato"),
            control: Control::Switch { on: true },
        },
    ]
}

#[test]
fn settings_rows_mirror_the_windows_controls() {
    let mut m = Model::default();
    let mut p = test_panel(PanelKind::Settings, rows(), 600.0);
    p.focus = Stop::Row(1);
    m.panel = Some(Panel::Settings(p));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    type Line<'a> = (Key, Option<Key>, Role, &'a str, Option<bool>, bool);
    let summary: Vec<Line> = specs
        .iter()
        .map(|s| {
            (
                s.key,
                s.parent,
                s.role,
                s.name.as_str(),
                s.checked,
                s.focused,
            )
        })
        .collect();
    let settings = Some(Key::Settings);
    assert_eq!(
        summary,
        vec![
            (
                Key::Settings,
                None,
                Role::Group,
                i18n::settings_title(),
                None,
                false
            ),
            (
                Key::SettingsClose,
                settings,
                Role::Button,
                i18n::settings_close(),
                None,
                false
            ),
            (
                Key::Row(0),
                settings,
                Role::Button,
                "Lingua audio",
                None,
                false
            ),
            (
                Key::Row(1),
                settings,
                Role::Group,
                "Sottotitoli",
                None,
                false
            ),
            (
                Key::Segment(1, 0),
                Some(Key::Row(1)),
                Role::Radio,
                "Auto",
                Some(false),
                false
            ),
            (
                Key::Segment(1, 1),
                Some(Key::Row(1)),
                Role::Radio,
                "Sempre",
                Some(false),
                false
            ),
            (
                Key::Segment(1, 2),
                Some(Key::Row(1)),
                Role::Radio,
                "Mai",
                Some(true),
                true
            ),
            (
                Key::Row(2),
                settings,
                Role::Switch,
                "Riprendi",
                Some(true),
                false
            ),
        ]
    );
    assert_eq!(
        find(&specs, Key::Row(0)).description.as_deref(),
        Some("Inglese")
    );
    assert_eq!(
        find(&specs, Key::Row(2)).description.as_deref(),
        Some("Dal punto lasciato")
    );
    let row = find(&specs, Key::Row(1)).bounds;
    let second = find(&specs, Key::Segment(1, 1)).bounds;
    assert!(
        second.x > 0.0 && second.y == 0.0 && second.w * 3.0 <= row.w + 0.5,
        "relative to the row"
    );

    // Closed (sliding out): nothing of it is exposed.
    m.panel_open = false;
    assert!(describe(&m, 1280.0, 720.0).is_empty());
}

#[test]
fn an_action_row_is_a_button_that_says_its_value() {
    let mut m = Model::default();
    let row = Row {
        id: RowId::SpeechSpace,
        detail: None,
        label: "Spazio",
        hint: None,
        control: Control::Action {
            value: "190 MB".into(),
            button: "Elimina",
            enabled: true,
        },
    };
    let mut p = test_panel(PanelKind::Settings, vec![row], 600.0);
    p.focus = Stop::Row(0);
    m.panel = Some(Panel::Settings(p));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let spec = find(&specs, Key::Row(0));
    assert_eq!((spec.role, spec.name.as_str()), (Role::Button, "Spazio"));
    assert_eq!(spec.description.as_deref(), Some("190 MB"));
    assert!(spec.focusable && spec.focused);
    assert!(spec.enabled);
}

#[test]
fn a_disabled_action_row_is_exposed_as_disabled() {
    let mut m = Model::default();
    let row = Row {
        id: RowId::SpeechSpace,
        detail: None,
        label: "Spazio",
        hint: None,
        control: Control::Action {
            value: "0 MB".into(),
            button: "Elimina",
            enabled: false,
        },
    };
    m.panel = Some(Panel::Settings(test_panel(
        PanelKind::Settings,
        vec![row],
        600.0,
    )));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    assert!(!find(&specs, Key::Row(0)).enabled);
}

#[test]
fn a_disabled_choice_is_off_and_never_selected_or_focused() {
    let mut m = Model::default();
    let row = Row {
        id: RowId::SubtitleMode,
        detail: None,
        label: "Sottotitoli",
        hint: None,
        control: Control::Segmented {
            options: vec!["Auto".into(), "Sempre".into(), "Mai".into()],
            selected: 1,
            disabled: vec![false, true, false],
            stored: None,
        },
    };
    let mut p = test_panel(PanelKind::Settings, vec![row], 600.0);
    p.focus = Stop::Row(0);
    m.panel = Some(Panel::Settings(p));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let on = find(&specs, Key::Segment(0, 0));
    assert!(on.enabled && on.focusable);
    let off = find(&specs, Key::Segment(0, 1));
    assert!(!off.enabled && !off.focusable);
    assert_eq!((off.checked, off.focused), (Some(false), false));
}

#[test]
fn about_panel_lists_buttons_version_and_components() {
    let mut m = Model::default();
    let components = vec![Component {
        name: "mpv".into(),
        version: "0.40".into(),
        licence: "LGPL".into(),
    }];
    let mut a = AboutPanel::new("1.0", components, true, false, 600.0);
    a.focus = AboutPart::Licences;
    let version = format!("{} {}", i18n::about_version(), a.version);
    m.panel = Some(Panel::About(a));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let summary: Vec<(Key, Role, &str, bool)> = specs
        .iter()
        .map(|s| (s.key, s.role, s.name.as_str(), s.focused))
        .collect();
    assert_eq!(
        summary,
        vec![
            (Key::About, Role::Group, i18n::menu_about(), false),
            (Key::AboutClose, Role::Button, i18n::about_close(), false),
            (Key::AboutVersion, Role::Label, version.as_str(), false),
            (
                Key::AboutLicences,
                Role::Button,
                i18n::about_open_licenses(),
                true
            ),
            (Key::AboutItem(0), Role::Label, "mpv, 0.40, LGPL", false),
        ]
    );
}

#[test]
fn shortcuts_panel_lists_the_close_button_then_headings_and_shortcuts() {
    i18n::set_language(i18n::Lang::En);
    let mut m = Model::default();
    let groups = lanterna_core::input::shortcut_groups(
        lanterna_core::input::Platform::Linux,
        &text_of,
        false,
    );
    let panel = ShortcutsPanel::new(groups, 700.0, 600.0, &|t: &str, _| t.len() as f32 * 7.0);
    let spoken = panel.items();
    m.panel = Some(Panel::Shortcuts(panel));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(specs.len(), 2 + spoken.len());
    assert_eq!(
        (specs[0].key, specs[0].role, specs[0].name.as_str()),
        (Key::Shortcuts, Role::Group, i18n::shortcuts_title())
    );
    assert_eq!(
        (specs[1].key, specs[1].role, specs[1].name.as_str()),
        (Key::ShortcutsClose, Role::Button, i18n::shortcuts_close())
    );
    assert_eq!(specs[2].name, "Playback");
    assert_eq!(specs[3].name, "Space or K: Play / pause");
    assert!(specs[2..].iter().all(|s| s.role == Role::Label));
}

#[test]
fn playlist_panel_lists_the_close_button_the_list_and_its_rows() {
    i18n::set_language(i18n::Lang::En);
    let mut m = Model::default();
    let paths = (0..3)
        .map(|i| std::path::PathBuf::from(format!("/media/clip {i}.mp4")))
        .collect();
    let mut panel = PlaylistPanel::new(360.0, 400.0, paths, 1);
    panel.focus_part(PlaylistPart::File(2));
    m.panel = Some(Panel::Playlist(panel));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let shape: Vec<_> = specs
        .iter()
        .map(|s| (s.key, s.role, s.name.as_str(), s.parent))
        .collect();
    assert_eq!(
        shape,
        [
            (Key::Playlist, Role::Group, "Playlist", None),
            (
                Key::PlaylistClose,
                Role::Button,
                "Close playlist",
                Some(Key::Playlist)
            ),
            (
                Key::PlaylistList,
                Role::List,
                "Playlist",
                Some(Key::Playlist)
            ),
            (
                Key::PlaylistItem(0),
                Role::ListItem,
                "clip 0.mp4",
                Some(Key::PlaylistList)
            ),
            (
                Key::PlaylistItem(1),
                Role::ListItem,
                "clip 1.mp4",
                Some(Key::PlaylistList)
            ),
            (
                Key::PlaylistItem(2),
                Role::ListItem,
                "clip 2.mp4",
                Some(Key::PlaylistList)
            ),
        ]
    );
    let selected: Vec<_> = specs.iter().map(|s| s.selected).collect();
    assert_eq!(selected[3..], [Some(false), Some(true), Some(false)]);
    let focused: Vec<_> = specs.iter().filter(|s| s.focused).map(|s| s.key).collect();
    assert_eq!(focused, [Key::PlaylistItem(2)]);
    assert!(specs[3..].iter().all(|s| s.focusable));
}

#[test]
fn gear_panel_names_its_rows_and_marks_the_chosen_one() {
    use crate::menus::{MenuFacts, MenuState, TrackItem};
    use crate::panels::gear::{GearPage, gear_panel};
    i18n::set_language(i18n::Lang::En);
    let state = MenuState {
        facts: MenuFacts {
            has_media: true,
            ..MenuFacts::default()
        },
        audio: vec![
            TrackItem {
                id: 1,
                label: "English".into(),
            },
            TrackItem {
                id: 2,
                label: "Italian".into(),
            },
        ],
        audio_current: Some(2),
        speed: 1.5,
        ..MenuState::default()
    };
    let mut m = playing();
    m.panel_open = true;
    m.panel = Some(Panel::Gear(gear_panel(&state, 500.0, 1, true)));
    let specs = describe(&m, 1280.0, 720.0);
    let gear: Vec<_> = specs
        .iter()
        .filter(|s| matches!(s.key, Key::Gear | Key::GearBack | Key::GearItem(_)))
        .map(|s| (s.key, s.role, s.name.as_str(), s.description.as_deref()))
        .collect();
    assert_eq!(
        gear,
        [
            (Key::Gear, Role::Group, "Settings", None),
            (Key::GearItem(0), Role::Button, "Speed", Some("1.5×")),
            (Key::GearItem(1), Role::Button, "Subtitles", Some("Off")),
            (Key::GearItem(2), Role::Button, "Audio", Some("Italian")),
            (Key::GearItem(3), Role::Button, "Sleep timer", Some("Off")),
        ]
    );
    assert!(find(&specs, Key::GearItem(0)).focused);

    // A sub-page has a Back button that names the page, and its choices are radio buttons.
    let mut panel = gear_panel(&state, 500.0, 1, true);
    panel.open_subpanel(GearPage::Audio, &state);
    m.panel = Some(Panel::Gear(panel));
    let specs = describe(&m, 1280.0, 720.0);
    let back = find(&specs, Key::GearBack);
    assert_eq!(
        (back.role, back.name.as_str(), back.description.as_deref()),
        (Role::Button, "Back", Some("Audio"))
    );
    let (english, italian) = (
        find(&specs, Key::GearItem(0)),
        find(&specs, Key::GearItem(1)),
    );
    assert_eq!((english.role, english.checked), (Role::Radio, Some(false)));
    assert_eq!((italian.role, italian.checked), (Role::Radio, Some(true)));
    assert!(italian.focused);
}

#[test]
fn the_layers_of_a_model_gear_are_switches_that_follow_their_state() {
    use crate::menus::{MenuFacts, MenuState};
    use crate::panels::gear::gear_panel;
    use lanterna_core::ModelViewState;
    use lanterna_core::model3d::{ModelLayer, ModelLayers};
    i18n::set_language(i18n::Lang::En);
    let state = |layers| MenuState {
        facts: MenuFacts {
            has_media: true,
            profile: lanterna_core::MediaProfile::for_kind(
                lanterna_core::media::formats::MediaKind::Model,
            ),
            model: Some(ModelViewState {
                triangles: true,
                wireframe: false,
                auto_rotate: false,
                layers,
                available: ModelLayers::only(ModelLayer::Color).with(ModelLayer::Glow),
            }),
            ..MenuFacts::default()
        },
        ..MenuState::default()
    };
    let mut m = playing();
    m.panel_open = true;
    let panel = gear_panel(&state(ModelLayers::only(ModelLayer::Color)), 500.0, 1, true);
    m.panel = Some(Panel::Gear(panel));
    let specs = describe(&m, 1280.0, 720.0);
    let rows: Vec<_> = specs
        .iter()
        .filter(|s| matches!(s.key, Key::GearItem(_)))
        .map(|s| (s.role, s.checked, s.focusable))
        .collect();
    assert_eq!(
        rows,
        [
            (Role::Switch, Some(true), true),
            (Role::Switch, Some(false), true)
        ]
    );
    // The panel is rebuilt in place when a key or the menu switches a layer; the row keeps its place.
    if let Some(Panel::Gear(g)) = m.panel.as_mut() {
        g.refresh(&state(ModelLayers::ALL));
    }
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(find(&specs, Key::GearItem(1)).checked, Some(true));
    assert!(find(&specs, Key::GearItem(0)).focused);
}

#[test]
fn volume_slider_reaches_130_locally_and_100_while_casting() {
    let mut m = playing();
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 600.0,
        volume: 125.0,
        ..BarView::default()
    });
    let specs = describe(&m, 1280.0, 720.0);
    let r = find(&specs, Key::Bar(WidgetId::Volume))
        .range
        .clone()
        .unwrap();
    assert_eq!((r.max, r.now), (130.0, 125.0));
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            casting: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 600.0,
        volume: 80.0,
        ..BarView::default()
    });
    let specs = describe(&m, 1280.0, 720.0);
    let r = find(&specs, Key::Bar(WidgetId::Volume))
        .range
        .clone()
        .unwrap();
    assert_eq!((r.max, r.now), (100.0, 80.0));
}

#[test]
fn messages_are_announced_politely_and_empty_ones_not_at_all() {
    assert_eq!(announcement("", false), None);
    assert_eq!(announcement("  \n", false), None);
    assert_eq!(
        announcement(" Volume 40% ", false),
        Some(("Volume 40%".to_owned(), Priority::Medium))
    );
    assert_eq!(
        announcement("Volume 40%", true),
        None,
        "not while a slider is dragged"
    );
    // Every message, an error included, is queued after the speech in progress.
    assert_eq!(
        Priority::Medium.gtk(),
        gtk::AccessibleAnnouncementPriority::Medium
    );
}

#[test]
fn drawn_controls_expose_the_role_and_state_a_screen_reader_acts_on() {
    assert_eq!(Role::Switch.gtk(), gtk::AccessibleRole::Switch);
    assert_eq!(Role::Radio.gtk(), gtk::AccessibleRole::Radio);
    assert_eq!(Role::ListItem.gtk(), gtk::AccessibleRole::ListItem);
    assert_eq!(Role::Button.gtk(), gtk::AccessibleRole::Button);
}

#[test]
fn the_speaker_and_the_slider_are_off_and_say_why_while_the_receiver_sets_the_volume() {
    let mut m = playing();
    let on = |m: &Model| describe(m, 1280.0, 720.0);
    for id in [WidgetId::Mute, WidgetId::Volume] {
        let specs = on(&m);
        let s = find(&specs, Key::Bar(id));
        assert!(s.enabled, "{id:?}");
        assert_eq!(s.description, None);
    }
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 600.0,
        volume: 40.0,
        passthrough: true,
        ..BarView::default()
    });
    let specs = on(&m);
    for id in [WidgetId::Mute, WidgetId::Volume] {
        let s = find(&specs, Key::Bar(id));
        assert!(!s.enabled, "{id:?}");
        assert_eq!(
            s.description.as_deref(),
            Some(i18n::text(i18n::Key::VolumePassthrough))
        );
    }
    // The other controls are not touched.
    assert!(find(&specs, Key::Bar(WidgetId::PlayPause)).enabled);
    // A mute that was set before still comes off: the speaker stays usable, the slider does not.
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            muted: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 600.0,
        volume: 40.0,
        passthrough: true,
        ..BarView::default()
    });
    let specs = on(&m);
    assert!(find(&specs, Key::Bar(WidgetId::Mute)).enabled);
    assert!(!find(&specs, Key::Bar(WidgetId::Volume)).enabled);
}

#[test]
fn the_statistics_panel_is_named_and_its_facts_read_as_label_and_value() {
    let mut m = playing();
    m.panel = Some(Panel::Settings(test_panel(
        PanelKind::Statistics,
        lanterna_core::panels::statistics::statistics_rows(None, &text_of),
        600.0,
    )));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let panel = find(&specs, Key::Settings);
    assert_eq!(panel.name, i18n::text(i18n::Key::StatisticsTitle));
    // The copy button, then one read-only group per fact; the facts cannot take the focus.
    let copy = find(&specs, Key::Row(0));
    assert_eq!(copy.role, Role::Button);
    assert!(copy.focusable);
    let source = find(&specs, Key::Row(1));
    assert_eq!(source.name, i18n::text(i18n::Key::StatisticsSource));
    assert_eq!(source.description.as_deref(), Some("\u{2014}"));
    assert!(!source.focusable);
}

#[test]
fn the_phone_remote_panel_describes_its_qr_code_with_the_link() {
    let mut m = playing();
    let link = "http://192.168.1.5:4000/r/abc/";
    m.panel = Some(Panel::Settings(test_panel(
        PanelKind::Remote,
        lanterna_core::panels::remote::remote_rows(link, "abc", &["192.168.1.9".into()], &text_of),
        600.0,
    )));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(
        find(&specs, Key::Settings).name,
        i18n::text(i18n::Key::RemoteTitle)
    );
    let qr = find(&specs, Key::Row(0));
    assert_eq!(qr.name, i18n::text(i18n::Key::RemoteScan));
    assert_eq!(qr.description.as_deref(), Some(link));
    assert!(!qr.focusable);
    // The link and the phones are buttons that say their content.
    let copy = find(&specs, Key::Row(1));
    assert_eq!(copy.role, Role::Button);
    assert_eq!(copy.description.as_deref(), Some(link));
    assert_eq!(
        find(&specs, Key::Row(3)).description.as_deref(),
        Some("192.168.1.9")
    );
}

#[test]
fn the_information_button_is_a_switch_named_after_its_panel_and_on_while_it_is_open() {
    let mut m = playing();
    m.bar
        .set_bar(lanterna_core::media::profile::BarSet::Picture);
    let mut view = BarView {
        facts: BarFacts {
            has_media: true,
            profile: lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Image),
            ..BarFacts::default()
        },

        ..BarView::default()
    };
    m.bar.apply_view(&view);
    let specs = describe(&m, 1280.0, 720.0);
    let info = find(&specs, Key::Bar(WidgetId::Info));
    assert_eq!(info.role, Role::Switch);
    assert_eq!(info.name, i18n::text(i18n::Key::ImageInfo));
    assert_eq!(info.checked, Some(false));
    assert!(info.enabled && info.focusable);
    view.facts.image_info_open = true;
    m.bar.apply_view(&view);
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(find(&specs, Key::Bar(WidgetId::Info)).checked, Some(true));
}

#[test]
fn the_motion_button_is_a_switch_named_after_what_it_does_and_on_while_the_clip_plays() {
    i18n::set_language(i18n::Lang::En);
    let mut m = playing();
    m.bar
        .set_bar(lanterna_core::media::profile::BarSet::Picture);
    let mut view = BarView {
        facts: BarFacts {
            has_media: true,
            profile: lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Image),
            ..BarFacts::default()
        },

        ..BarView::default()
    };
    m.bar.apply_view(&view);
    let specs = describe(&m, 1280.0, 720.0);
    assert!(
        specs.iter().all(|s| s.key != Key::Bar(WidgetId::Motion)),
        "a picture without a clip has no motion button"
    );
    view.facts.can_motion = true;
    m.bar.apply_view(&view);
    let specs = describe(&m, 1280.0, 720.0);
    let motion = find(&specs, Key::Bar(WidgetId::Motion));
    assert_eq!(motion.role, Role::Switch);
    assert_eq!(motion.name, i18n::text(i18n::Key::MotionPlay));
    assert_eq!(motion.checked, Some(false));
    assert!(motion.enabled && motion.focusable);
    view.facts.motion = true;
    m.bar.apply_view(&view);
    let specs = describe(&m, 1280.0, 720.0);
    let motion = find(&specs, Key::Bar(WidgetId::Motion));
    assert_eq!(motion.name, i18n::text(i18n::Key::MotionStop));
    assert_eq!(motion.checked, Some(true));
}
