use super::*;
use crate::ui::about::{AboutPanel, Component};
use crate::ui::model::BarView;
use crate::ui::orient_sphere::OrientView;
use crate::ui::settings::{Row, RowId, SettingsPanel};

fn playing() -> Model {
    let mut m = Model {
        wanted: true,
        empty: false,
        ..Model::default()
    };
    m.bar.set_width(layout::bar_width(1280.0, false));
    m.bar.apply_view(&BarView {
        has_media: true,
        position: 83.0,
        duration: 600.0,
        paused: false,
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
        (WidgetId::Previous, Role::Button, strings::acc_previous()),
        (WidgetId::PlayPause, Role::Button, strings::acc_pause()),
        (WidgetId::Next, Role::Button, strings::acc_next()),
        (WidgetId::Elapsed, Role::Label, "Tempo trascorso: 01:23"),
        (WidgetId::Seek, Role::Slider, strings::acc_seek()),
        (WidgetId::Total, Role::Button, "Durata: 10:00"),
        (WidgetId::Mute, Role::Button, strings::acc_mute()),
        (WidgetId::Volume, Role::Slider, strings::acc_volume()),
        (WidgetId::Subtitles, Role::Button, strings::acc_subtitles()),
        (
            WidgetId::Fullscreen,
            Role::Button,
            strings::acc_fullscreen(),
        ),
    ];
    assert_eq!(
        specs.len(),
        table.len(),
        "the PiP buttons are not part of the full bar"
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
        (0.0, 100.0, 40.0, None)
    );
    assert!(
        !find(&specs, Key::Bar(WidgetId::Elapsed)).focusable,
        "a plain label takes no focus"
    );
    assert!(
        !find(&specs, Key::Bar(WidgetId::Previous)).enabled,
        "no previous file"
    );

    // Paused, muted, full screen: the names say what a press does.
    m.bar.apply_view(&BarView {
        has_media: true,
        duration: 600.0,
        paused: true,
        muted: true,
        volume: 40.0,
        fullscreen: true,
        ..BarView::default()
    });
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::PlayPause)).name,
        strings::acc_play()
    );
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::Mute)).name,
        strings::acc_unmute()
    );
    assert_eq!(
        find(&specs, Key::Bar(WidgetId::Fullscreen)).name,
        strings::acc_windowed()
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
            has_media: true,
            position,
            duration: 600.0,
            paused,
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
    let bar = layout::bar_rect(1280.0, 720.0, 0.0, false);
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
    m.panel = Some(Panel::Settings(SettingsPanel::new(Vec::new(), 600.0)));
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
            strings::acc_pause(),
            strings::pip_restore(),
            strings::pip_close()
        ]
    );
    assert!(specs.iter().all(|s| s.role == Role::Button));
}

#[test]
fn the_audio_window_names_its_title_details_and_player_controls() {
    let mut m = playing();
    m.audio = Some(super::super::layer::AudioView {
        compact: true,
        top: 47.0,
        title: "Song".into(),
        details: "Artist \u{b7} Album".into(),
        cover: None,
    });
    m.bar.set_audio(true);
    m.bar.set_width(layout::audio_bar_width(440.0, 160.0));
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
        (Role::Button, strings::reset_view())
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
            disabled: Vec::new(),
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
            disabled: Vec::new(),
            label: "Sottotitoli",
            hint: None,
            control: Control::Segmented {
                options: vec!["Auto".into(), "Sempre".into(), "Mai".into()],
                selected: 2,
            },
        },
        Row {
            id: RowId::RememberPosition,
            detail: None,
            disabled: Vec::new(),
            label: "Riprendi",
            hint: Some("Dal punto lasciato"),
            control: Control::Switch { on: true },
        },
    ]
}

#[test]
fn settings_rows_mirror_the_windows_controls() {
    let mut m = Model::default();
    let mut p = SettingsPanel::new(rows(), 600.0);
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
                strings::settings_title(),
                None,
                false
            ),
            (
                Key::SettingsClose,
                settings,
                Role::Button,
                strings::settings_close(),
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
                Role::CheckBox,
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
        disabled: Vec::new(),
        label: "Spazio",
        hint: None,
        control: Control::Action {
            value: "190 MB".into(),
            button: "Elimina",
        },
    };
    let mut p = SettingsPanel::new(vec![row], 600.0);
    p.focus = Stop::Row(0);
    m.panel = Some(Panel::Settings(p));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let spec = find(&specs, Key::Row(0));
    assert_eq!((spec.role, spec.name.as_str()), (Role::Button, "Spazio"));
    assert_eq!(spec.description.as_deref(), Some("190 MB"));
    assert!(spec.focusable && spec.focused);
}

#[test]
fn about_panel_lists_buttons_version_and_components() {
    let mut m = Model::default();
    let components = vec![Component {
        name: "mpv".into(),
        version: "0.40".into(),
        licence: "LGPL".into(),
    }];
    let mut a = AboutPanel::new(components, true, false, 600.0);
    a.focus = AboutPart::Licences;
    let version = format!("{} {}", strings::about_version(), a.version);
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
            (Key::About, Role::Group, strings::menu_about(), false),
            (Key::AboutClose, Role::Button, strings::about_close(), false),
            (Key::AboutVersion, Role::Label, version.as_str(), false),
            (
                Key::AboutLicences,
                Role::Button,
                strings::about_open_licenses(),
                true
            ),
            (Key::AboutItem(0), Role::Label, "mpv, 0.40, LGPL", false),
        ]
    );
}

#[test]
fn shortcuts_panel_lists_the_close_button_then_headings_and_shortcuts() {
    strings::set_language(strings::Lang::En);
    let mut m = Model::default();
    let panel = ShortcutsPanel::new(700.0, 600.0, &|t: &str, _| t.len() as f32 * 7.0);
    let spoken = panel.items();
    m.panel = Some(Panel::Shortcuts(panel));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    assert_eq!(specs.len(), 2 + spoken.len());
    assert_eq!(
        (specs[0].key, specs[0].role, specs[0].name.as_str()),
        (Key::Shortcuts, Role::Group, strings::shortcuts_title())
    );
    assert_eq!(
        (specs[1].key, specs[1].role, specs[1].name.as_str()),
        (
            Key::ShortcutsClose,
            Role::Button,
            strings::shortcuts_close()
        )
    );
    assert_eq!(specs[2].name, "Playback");
    assert_eq!(specs[3].name, "Space or K: Play / pause");
    assert!(specs[2..].iter().all(|s| s.role == Role::Label));
}

#[test]
fn playlist_panel_lists_the_close_button_the_list_and_its_rows() {
    strings::set_language(strings::Lang::En);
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
