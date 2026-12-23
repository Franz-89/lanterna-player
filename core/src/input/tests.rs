use super::*;
use crate::media::formats::MediaKind;
use crate::media::profile::{KeyScope, MediaProfile};
use std::collections::HashMap;

const SCOPES: [KeyScope; 3] = [KeyScope::Timed, KeyScope::Image, KeyScope::Model];

fn mods(names: &str) -> Mods {
    Mods {
        primary: names.contains("primary"),
        control: names.contains("control"),
        shift: names.contains("shift"),
        alt: names.contains("alt"),
    }
}

fn key(platform: Platform, key: Key, held: &str, scope: KeyScope) -> Option<Command> {
    command_for_key(platform, key, mods(held), false, scope)
}

/// The catalog names are the texts here, so a test reads which text was asked for.
fn names(id: &'static str) -> &'static str {
    id
}

/// The English texts, so a test reads what the user reads.
fn english(id: &'static str) -> &'static str {
    match id {
        "key_ctrl" => "Ctrl",
        "key_shift" => "Shift",
        "key_alt" => "Alt",
        "key_space" => "Space",
        "key_left" => "Left arrow",
        "shortcuts_spoken" => "{keys}: {description}",
        "shortcuts_spoken_or" => " or ",
        other => other,
    }
}

fn situation(kind: MediaKind) -> Situation {
    Situation {
        has_media: true,
        profile: MediaProfile::for_kind(kind),
        ..Situation::default()
    }
}

#[test]
fn a_key_has_one_command_per_mode_and_platform() {
    for platform in Platform::ALL {
        let rows: Vec<&Row> = ROWS.iter().filter(|r| r.platforms.has(platform)).collect();
        for (i, a) in rows.iter().enumerate() {
            for b in &rows[i + 1..] {
                let together = a.scope.overlaps(b.scope)
                    && [true, false]
                        .iter()
                        .any(|focus| a.when.holds(*focus) && b.when.holds(*focus));
                // On the Mac the focused controls read Space and Enter before anyone else.
                assert!(
                    a.chord != b.chord || !together,
                    "{platform:?}: {:?} is both {:?} and {:?}",
                    a.chord,
                    a.command,
                    b.command
                );
            }
        }
    }
}

#[test]
fn every_row_of_the_window_answers_its_own_key() {
    for platform in Platform::ALL {
        for row in ROWS.iter().filter(|r| r.is_for_window(platform)) {
            let focused = row.when == When::Focused;
            for scope in SCOPES.into_iter().filter(|s| row.scope.matches(*s)) {
                assert_eq!(
                    command_for_key(platform, row.chord.key, row.chord.mods, focused, scope),
                    Some(row.command),
                    "{platform:?} {:?} {scope:?}",
                    row.chord
                );
            }
        }
    }
}

#[test]
fn keys_and_chords_are_written_in_their_normal_form() {
    for row in ROWS {
        if let Key::Char(c) = row.chord.key {
            assert_eq!(Key::typed(c), row.chord.key, "{c:?} can never be typed");
        }
        assert!(
            !row.chord.mods.control || !(row.platforms.windows || row.platforms.linux),
            "only a Mac has a Control key apart from the primary one: {:?}",
            row.chord
        );
        assert!(row.platforms.macos || row.mac == MacOwner::Window);
    }
}

#[test]
fn shift_is_optional_unless_a_row_asks_for_it() {
    use Command as C;
    for p in Platform::ALL {
        let timed = |k, held: &str| key(p, k, held, KeyScope::Timed);
        assert_eq!(timed(Key::Char('k'), "shift"), Some(C::TogglePause));
        assert_eq!(timed(Key::Left, "shift"), Some(C::FrameOrMinute(-1)));
        assert_eq!(timed(Key::Left, ""), Some(C::SeekStep(-1)));
        assert_eq!(timed(Key::Char('x'), "shift"), Some(C::MarkIntro));
        assert_eq!(timed(Key::Char('x'), ""), Some(C::SkipIntro));
        // `+` needs Shift on many keyboards.
        assert_eq!(timed(Key::Char('+'), "primary shift"), Some(C::ZoomView(1)));
    }
}

#[test]
fn alt_gr_types_characters_and_runs_no_ctrl_shortcut() {
    for p in [Platform::Windows, Platform::Linux] {
        assert_eq!(key(p, Key::Char('s'), "primary alt", KeyScope::Timed), None);
        assert_eq!(
            key(p, Key::Enter, "primary alt", KeyScope::Timed),
            Some(Command::ToggleFullscreen)
        );
    }
}

#[test]
fn the_keys_of_each_platform_stay_its_own() {
    use Command as C;
    use Platform::{Linux, MacOs, Windows};
    let timed = |p, k, held: &str| key(p, k, held, KeyScope::Timed);
    let right = C::LookStep { yaw: 1, pitch: 0 };
    for p in [Windows, Linux] {
        assert_eq!(timed(p, Key::Char('q'), ""), Some(C::Quit));
        assert_eq!(timed(p, Key::Char('w'), "primary"), Some(C::Quit));
        assert_eq!(timed(p, Key::F(11), ""), Some(C::ToggleFullscreen));
        assert_eq!(timed(p, Key::Print, ""), Some(C::Screenshot));
        assert_eq!(timed(p, Key::Right, "primary"), Some(right));
        assert_eq!(timed(p, Key::Right, "alt"), None);
    }
    assert_eq!(
        timed(Linux, Key::typed('/'), "primary"),
        Some(C::ShowShortcuts)
    );
    assert_eq!(timed(Windows, Key::typed('/'), "primary"), None);
    assert_eq!(timed(Linux, Key::Char('q'), "primary"), Some(C::Quit));

    assert_eq!(timed(MacOs, Key::Char('q'), ""), None);
    assert_eq!(timed(MacOs, Key::F(11), ""), None);
    assert_eq!(timed(MacOs, Key::Right, "alt"), Some(right));
    assert_eq!(timed(MacOs, Key::Right, "primary"), None);
    assert_eq!(
        timed(MacOs, Key::Right, "control"),
        None,
        "Mission Control's"
    );
    assert_eq!(timed(MacOs, Key::Enter, "control"), Some(C::ShowMenu));
    assert_eq!(
        timed(MacOs, Key::Char('v'), "primary"),
        Some(C::PasteAddress)
    );
    assert_eq!(
        timed(MacOs, Key::Char('o'), "primary"),
        None,
        "the menu bar's"
    );
}

#[test]
fn the_menu_bar_of_the_mac_has_its_key_equivalents() {
    let chord = |command| menu_bar_chord(command).map(|c| c.label(Platform::MacOs, &names));
    assert_eq!(chord(Command::Screenshot).as_deref(), Some("⇧⌘S"));
    assert_eq!(chord(Command::ToggleFullscreen).as_deref(), Some("⌃⌘F"));
    assert_eq!(chord(Command::TogglePause).as_deref(), Some("key_space"));
    assert_eq!(chord(Command::SeekStep(1)).as_deref(), Some("→"));
    // Bare keys of pictures would hide the ones of video.
    for command in [
        Command::ToggleSlideshow,
        Command::ImageToggleActualSize,
        Command::RotateStep(1),
        Command::Quit,
    ] {
        assert_eq!(menu_bar_chord(command), None, "{command:?}");
    }
}

#[test]
fn space_and_enter_press_the_focused_control() {
    for p in [Platform::Windows, Platform::Linux] {
        for k in [Key::Space, Key::Enter] {
            assert_eq!(
                command_for_key(p, k, Mods::default(), true, KeyScope::Timed),
                Some(Command::ActivateFocused)
            );
        }
    }
}

#[test]
fn only_what_makes_sense_held_repeats() {
    assert!(Command::SeekStep(1).repeats());
    assert!(Command::VolumeStep(-1).repeats());
    assert!(Command::SubtitleDelay(100).repeats());
    assert!(Command::ImageZoom(1).repeats());
    for once in [
        Command::SpeedStep(1),
        Command::TogglePause,
        Command::ToggleMute,
        Command::NextFile,
        Command::ToggleFullscreen,
        Command::SeekPercent(3),
    ] {
        assert!(!once.repeats(), "{once:?}");
    }
}

#[test]
fn with_nothing_open_only_the_commands_of_the_app_run() {
    let empty = Situation::default();
    for command in [
        Command::OpenFile,
        Command::PasteAddress,
        Command::VolumeStep(1),
        Command::CycleSleepTimer,
        Command::ShowShortcuts,
        Command::Quit,
        Command::CloseWindow,
    ] {
        assert_eq!(command.resolve(&empty), Some(command));
    }
    for command in [
        Command::TogglePause,
        Command::SeekStep(1),
        Command::Screenshot,
        Command::ShowPlaylist,
        Command::NextFile,
        Command::LookStep { yaw: 1, pitch: 0 },
    ] {
        assert_eq!(command.resolve(&empty), None);
    }
}

#[test]
fn a_file_answers_only_what_its_kind_has() {
    let (video, audio, picture) = (
        situation(MediaKind::Video),
        situation(MediaKind::Audio),
        situation(MediaKind::Image),
    );
    let runs = |c: Command, now: &Situation| c.resolve(now).is_some();
    for command in [
        Command::TogglePause,
        Command::SeekStep(1),
        Command::VolumeStep(1),
        Command::SpeedStep(1),
        Command::CycleSleepTimer,
    ] {
        assert!(runs(command, &video) && runs(command, &audio));
        assert!(!runs(command, &picture), "{command:?}");
    }
    for command in [
        Command::ToggleSubtitles,
        Command::TogglePip,
        Command::ToggleFillScreen,
        Command::SkipIntro,
    ] {
        assert!(runs(command, &video));
        assert!(!runs(command, &audio) && !runs(command, &picture));
    }
    assert!(runs(Command::Screenshot, &picture) && !runs(Command::Screenshot, &audio));
    for command in [
        Command::ToggleSlideshow,
        Command::ImageZoom(1),
        Command::RotateStep(1),
        Command::ShowImageInfo,
        Command::EditPicture,
    ] {
        assert!(runs(command, &picture), "{command:?}");
    }
    assert!(!runs(Command::EditPicture, &video));
    let sphere = Situation {
        is_360: true,
        ..picture
    };
    assert!(!runs(Command::EditPicture, &sphere));
    assert!(!runs(Command::ToggleSlideshow, &video));
}

#[test]
fn shift_arrow_is_a_frame_while_paused_and_a_minute_otherwise() {
    let playing = situation(MediaKind::Video);
    let paused = Situation {
        paused: true,
        ..playing
    };
    let minute = Some(Command::SeekSecs(-60.0));
    assert_eq!(Command::FrameOrMinute(-1).resolve(&playing), minute);
    assert_eq!(
        Command::FrameOrMinute(-1).resolve(&paused),
        Some(Command::FrameStep(-1))
    );
    assert_eq!(Command::FrameStep(1).resolve(&playing), None);
    let song = Situation {
        paused: true,
        ..situation(MediaKind::Audio)
    };
    assert_eq!(Command::FrameOrMinute(-1).resolve(&song), minute);
    let on_tv = Situation {
        casting: true,
        ..paused
    };
    assert_eq!(Command::FrameOrMinute(-1).resolve(&on_tv), minute);
}

#[test]
fn the_tv_has_no_speed_loop_chapters_or_frames() {
    let on_tv = Situation {
        casting: true,
        paused: true,
        ..situation(MediaKind::Video)
    };
    for command in [
        Command::SpeedStep(1),
        Command::SpeedReset,
        Command::NextChapter,
        Command::PreviousChapter,
        Command::RepeatAb,
        Command::FrameStep(1),
    ] {
        assert_eq!(command.resolve(&on_tv), None, "{command:?}");
    }
    assert!(Command::VolumeStep(1).resolve(&on_tv).is_some());
}

#[test]
fn the_picture_keys_act_on_the_view_of_a_picture_shown_as_a_sphere() {
    let flat = situation(MediaKind::Image);
    let sphere = Situation {
        is_360: true,
        ..flat
    };
    assert_eq!(
        Command::ImageZoom(2).resolve(&sphere),
        Some(Command::ZoomView(2))
    );
    for command in [
        Command::ImageToggleActualSize,
        Command::ImageResetView,
        Command::RotateStep(-1),
    ] {
        assert_eq!(command.resolve(&flat), Some(command));
        assert_eq!(command.resolve(&sphere), Some(Command::ResetView));
    }
    let look = Command::LookStep { yaw: 0, pitch: 1 };
    assert_eq!(look.resolve(&flat), None);
    assert_eq!(look.resolve(&sphere), Some(look));
}

#[test]
fn the_panel_lists_each_topic_once_and_every_listed_key() {
    for platform in Platform::ALL {
        let groups = shortcut_groups(platform, &names, false);
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        let topics = Topic::ALL.iter().filter(|topic| **topic != Topic::Models);
        assert_eq!(titles, topics.map(|t| t.title_id()).collect::<Vec<_>>());
        let shown: usize = groups
            .iter()
            .flat_map(|g| &g.entries)
            .map(|e| e.alternatives.len())
            .sum();
        let listed = ROWS
            .iter()
            .filter(|r| r.listed && r.platforms.has(platform) && r.scope != KeyScope::Model)
            .count();
        assert_eq!(shown, listed, "{platform:?}");
        for entry in groups.iter().flat_map(|g| &g.entries) {
            let mut seen = entry.alternatives.clone();
            seen.dedup();
            assert_eq!(seen.len(), entry.alternatives.len(), "{entry:?}");
        }
    }
}

#[test]
fn with_a_model_open_the_panel_lists_only_what_acts_on_it() {
    let ctrl = |platform| {
        if platform == Platform::MacOs {
            "⌘"
        } else {
            "key_ctrl"
        }
    };
    for platform in Platform::ALL {
        let groups = shortcut_groups(platform, &names, true);
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "menu_playback",
                "shortcuts_window",
                "model_files",
                "shortcuts_general",
                "shortcuts_focus"
            ],
            "{platform:?}"
        );
        let lines = |title: &str| -> Vec<&str> {
            let group = groups.iter().find(|g| g.title == title).unwrap();
            group
                .entries
                .iter()
                .map(|e| e.description.as_str())
                .collect()
        };
        assert_eq!(
            lines("menu_playback"),
            ["shortcut_playlist", "acc_previous", "acc_next"]
        );
        assert_eq!(
            lines("shortcuts_window"),
            ["acc_fullscreen", "acc_windowed"]
        );
        assert_eq!(
            lines("model_files"),
            [
                "shortcut_look",
                "acc_previous",
                "acc_next",
                "model_auto_rotate",
                "image_info",
                "model_wireframe",
                "model_layer_color",
                "model_layer_relief",
                "model_layer_metal",
                "model_layer_glow",
                "model_layer_shadows",
                "shortcut_zoom_in",
                "shortcut_zoom_out",
                "reset_view",
            ]
        );
        for gone in ["statistics_title", "menu_screenshot"] {
            assert!(!lines("shortcuts_general").contains(&gone), "{gone}");
        }
        let models = groups.iter().find(|g| g.title == "model_files").unwrap();
        let reset = models.entries.last().unwrap();
        assert_eq!(reset.alternatives, [[ctrl(platform), "0"]]);
    }
}

#[test]
fn a_line_of_the_panel_shows_symbols_and_speaks_words() {
    let first = &shortcut_groups(Platform::Windows, &english, false)[0].entries[0];
    assert_eq!(first.alternatives, [["Space"], ["K"]]);
    assert_eq!(first.spoken, "Space or K: shortcut_play_pause");
    let frame = Chord {
        mods: mods("shift"),
        key: Key::Left,
    };
    assert_eq!(frame.label(Platform::Windows, &english), "Shift+←");
    assert_eq!(frame.label(Platform::MacOs, &english), "⇧←");
    assert_eq!(
        frame.caps(Platform::MacOs, true, &english),
        ["⇧", "Left arrow"]
    );
}

#[test]
fn a_model_has_its_own_keys_and_the_look_keys() {
    let model = KeyScope::Model;
    let open = situation(MediaKind::Model);
    for platform in Platform::ALL {
        let primary = "primary";
        let look = if platform == Platform::MacOs {
            "alt"
        } else {
            "primary"
        };
        for (pressed, held, command) in [
            (Key::Left, "", Command::PreviousFile),
            (Key::Right, "", Command::NextFile),
            (Key::Space, "", Command::ToggleTurntable),
            (Key::Char('w'), "", Command::ToggleWireframe),
            (Key::Char('i'), "", Command::ShowImageInfo),
            (Key::Char('+'), "", Command::ModelZoom(1)),
            (Key::Char('+'), primary, Command::ModelZoom(1)),
            (Key::Char('-'), "", Command::ModelZoom(-1)),
            (Key::Char('-'), primary, Command::ModelZoom(-1)),
            (Key::Char('0'), primary, Command::ModelResetView),
            (Key::Left, look, Command::LookStep { yaw: -1, pitch: 0 }),
            (Key::Up, look, Command::LookStep { yaw: 0, pitch: 1 }),
            (Key::Char('p'), "", Command::PreviousFile),
            (Key::Char('n'), "", Command::NextFile),
            (Key::Char('f'), "", Command::ToggleFullscreen),
        ] {
            assert_eq!(
                key(platform, pressed, held, model),
                Some(command),
                "{platform:?} {held} {pressed:?}"
            );
            assert_eq!(command.resolve(&open), Some(command), "{command:?}");
        }
    }
}

#[test]
fn the_digits_switch_the_layers_of_a_model_that_has_them() {
    use crate::model3d::{ModelLayer, ModelLayers};
    let model = KeyScope::Model;
    let has = |layers| Situation {
        model_layers: layers,
        ..situation(MediaKind::Model)
    };
    for platform in Platform::ALL {
        for (digit, layer) in ['1', '2', '3', '4', '5'].into_iter().zip(ModelLayer::ALL) {
            let command = Command::ToggleModelLayer(layer);
            assert_eq!(
                key(platform, Key::Char(digit), "", model),
                Some(command),
                "{platform:?} {digit}"
            );
            // Only the layers the file has: another one does nothing.
            assert_eq!(command.resolve(&has(ModelLayers::ALL)), Some(command));
            assert_eq!(
                command.resolve(&has(ModelLayers::only(layer))),
                Some(command)
            );
            assert_eq!(command.resolve(&has(ModelLayers::ALL.without(layer))), None);
            assert_eq!(command.resolve(&has(ModelLayers::NONE)), None);
            // A video keeps the digits for the seek, and has no layers.
            assert_eq!(command.resolve(&situation(MediaKind::Video)), None);
        }
        assert_eq!(
            key(platform, Key::Char('5'), "", KeyScope::Timed),
            Some(Command::SeekPercent(5))
        );
    }
    let tip = |layer| {
        tooltip_key(
            Platform::Windows,
            Command::ToggleModelLayer(layer),
            model,
            &english,
        )
    };
    assert_eq!(tip(ModelLayer::Color).as_deref(), Some("1"));
    assert_eq!(tip(ModelLayer::Shadows).as_deref(), Some("5"));
}

#[test]
fn a_model_answers_nothing_of_a_video_and_a_video_nothing_of_a_model() {
    let open = situation(MediaKind::Model);
    for command in [
        Command::TogglePause,
        Command::SeekStep(1),
        Command::SeekPercent(3),
        Command::FrameOrMinute(1),
        Command::FrameStep(1),
        Command::VolumeStep(1),
        Command::ToggleMute,
        Command::SpeedStep(1),
        Command::NextChapter,
        Command::SkipIntro,
        Command::MarkIntro,
        Command::CycleSleepTimer,
        Command::ToggleSubtitles,
        Command::CycleAudio,
        Command::ToggleClearerDialogue,
        Command::CycleRepeat,
        Command::RepeatAb,
        Command::ToggleFillScreen,
        Command::Screenshot,
        Command::ShowStatistics,
        Command::TogglePip,
        Command::ZoomView(1),
        Command::ResetView,
        Command::ToggleSlideshow,
        Command::ImageZoom(1),
        Command::ImageResetView,
        Command::ToggleMotion,
        Command::RotateStep(1),
    ] {
        assert_eq!(command.resolve(&open), None, "{command:?}");
    }
    let own = [
        Command::ModelZoom(1),
        Command::ModelResetView,
        Command::ToggleTurntable,
        Command::ToggleWireframe,
    ];
    for command in own {
        for kind in [MediaKind::Video, MediaKind::Audio, MediaKind::Image] {
            assert_eq!(command.resolve(&situation(kind)), None, "{command:?}");
        }
        assert_eq!(command.resolve(&Situation::default()), None);
    }
    for command in [
        Command::ShowPlaylist,
        Command::OpenSettings,
        Command::OpenFile,
    ] {
        assert_eq!(command.resolve(&open), Some(command));
    }
}

#[test]
fn hints_name_the_key_of_the_open_kind_of_file() {
    let hint = |command, scope| {
        chord_of(Platform::Linux, command, scope).map(|c| c.label(Platform::Linux, &english))
    };
    let tip = |command, scope| tooltip_key(Platform::Windows, command, scope, &english);
    let (timed, image) = (KeyScope::Timed, KeyScope::Image);
    assert_eq!(hint(Command::CycleRepeat, timed).as_deref(), Some("Ctrl+R"));
    assert_eq!(hint(Command::PreviousFile, image).as_deref(), Some("←"));
    assert_eq!(hint(Command::PreviousFile, timed).as_deref(), Some("P"));
    assert_eq!(hint(Command::CloseWindow, timed), None);
    assert_eq!(tip(Command::ToggleFullscreen, timed).as_deref(), Some("f"));
    assert_eq!(tip(Command::TogglePause, timed).as_deref(), Some("k"));
    assert_eq!(tip(Command::PreviousFile, image).as_deref(), Some("←"));
    assert_eq!(tip(Command::RotateStep(1), image).as_deref(), Some("r"));
    assert_eq!(tip(Command::EditPicture, image).as_deref(), Some("e"));
    assert_eq!(tip(Command::EditPicture, timed), None);
    let model = KeyScope::Model;
    assert_eq!(tip(Command::PreviousFile, model).as_deref(), Some("←"));
    assert_eq!(
        tip(Command::ToggleTurntable, model).as_deref(),
        Some("Space")
    );
    assert_eq!(tip(Command::ToggleWireframe, model).as_deref(), Some("w"));
    assert_eq!(
        tip(Command::ModelResetView, model).as_deref(),
        Some("Ctrl+0")
    );
    assert_eq!(tip(Command::ShowImageInfo, model).as_deref(), Some("i"));
}

#[test]
fn every_text_of_the_table_is_in_the_catalogs() {
    let names_in = |file: &'static str| -> HashMap<&'static str, ()> {
        file.lines()
            .filter_map(|l| Some((l.split_once('=')?.0.trim(), ())))
            .collect()
    };
    let shared = names_in(include_str!("../../../shared/i18n/en.toml"));
    let mac = names_in(include_str!("../../../macos/i18n/en.toml"));
    for platform in Platform::ALL {
        for id in text_ids(platform) {
            let known =
                shared.contains_key(id) || (platform == Platform::MacOs && mac.contains_key(id));
            assert!(known, "{platform:?}: no text called {id}");
        }
    }
}

#[test]
fn the_volume_keys_of_a_focused_control() {
    let press = |on, k, held: &str, repeat, current, max| {
        volume_key(on, k, mods(held), repeat, current, 5, max)
    };
    let slider = VolumeControl::Slider;
    assert_eq!(
        press(slider, Key::Home, "", false, 75.0, 130.0),
        Some((0.0, false))
    );
    assert_eq!(
        press(slider, Key::End, "", false, 75.0, 130.0),
        Some((100.0, true))
    );
    assert_eq!(
        press(slider, Key::End, "", false, 100.0, 130.0),
        Some((130.0, true))
    );
    assert_eq!(press(slider, Key::End, "", true, 100.0, 130.0), None);
    assert_eq!(
        press(slider, Key::End, "", false, 100.0, 100.0),
        Some((100.0, true))
    );
    assert_eq!(
        press(slider, Key::PageUp, "", false, 95.0, 130.0),
        Some((105.0, true))
    );
    assert_eq!(
        press(slider, Key::PageDown, "", true, 105.0, 130.0),
        Some((95.0, false))
    );
    let speaker = VolumeControl::Mute;
    assert_eq!(press(speaker, Key::Home, "", false, 75.0, 130.0), None);
    assert_eq!(
        press(speaker, Key::Up, "", true, 75.0, 130.0),
        Some((80.0, true))
    );
    assert_eq!(press(speaker, Key::Left, "shift", false, 75.0, 130.0), None);
    assert_eq!(
        volume_key(speaker, Key::Left, Mods::default(), false, 75.0, 2, 130.0),
        Some((73.0, false)),
        "the arrows move by the step of the settings"
    );
}

#[test]
fn speed_goes_by_quarters_and_digits_by_tenths() {
    assert_eq!(step_speed(1.0, 1), 1.25);
    assert_eq!(step_speed(0.3, 1), 0.5, "back on a quarter");
    assert_eq!(step_speed(0.25, -1), 0.25);
    assert_eq!(step_speed(4.0, 1), 4.0);
    assert_eq!(percent_target(5, 200.0), 100.0);
    assert_eq!(percent_target(12, 200.0), 180.0);
}

#[test]
fn the_wheel_zooms_a_view_a_picture_or_a_model_and_is_the_volume_elsewhere() {
    // (model, is_360, image_zoom, primary, over the volume controls)
    assert_eq!(
        wheel_target(false, true, false, false, false),
        WheelTarget::Zoom
    );
    assert_eq!(
        wheel_target(false, true, false, false, true),
        WheelTarget::Volume
    );
    assert_eq!(
        wheel_target(false, true, false, true, true),
        WheelTarget::Zoom
    );
    for (primary, over) in [(false, false), (true, false), (false, true)] {
        for is_360 in [false, true] {
            let target = wheel_target(true, is_360, false, primary, over);
            assert_eq!(target, WheelTarget::Model);
        }
        assert_eq!(
            wheel_target(false, false, true, primary, over),
            WheelTarget::ImageZoom
        );
        assert_eq!(
            wheel_target(false, false, false, primary, over),
            WheelTarget::Volume
        );
    }
}
