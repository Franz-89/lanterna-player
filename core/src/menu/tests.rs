use super::*;
use crate::common::messages::{self, Word};
use crate::input::Platform;
use crate::media::formats::MediaKind;
use crate::media::log_video::{LogColors, LogProfile};
use crate::media::profile::MediaProfile;
use crate::media::sleep::{SleepAction, SleepSetting};
use crate::media::tracks::{PREFERRED_LANGUAGES, canonical_language};
use crate::speech::lang::{self, TRANSCRIPT_TARGETS};
use crate::subtitles::source::TranslateAvail;
use crate::{AbLoop, ImageViewState, ModelViewState};

/// The names of the texts are the texts, with the placeholders where a test needs to see the value.
fn names(id: &'static str) -> &'static str {
    match id {
        "sleep_minutes" => "{minutes} min",
        "osd_sleep_minutes" => "stops in {minutes} min",
        "menu_sleep_timer_on" => "sleep: {value}",
        "intro_mark_end_from" => "end, from {time}",
        "delay_ms" => "{value} ms",
        "menu_delay" => "delay {value}",
        "menu_speech_stop" | "menu_translate_stop" | "subtitle_sync_cancel" => "stop {percent}",
        "chapter" => "Chapter {number}",
        "chapter_with_title" => "Chapter {number}: {title}",
        "speed_label" => "{value}x",
        "decimal_separator" => ".",
        "seek_step" => "{value} s",
        other => other,
    }
}

fn facts(kind: MediaKind) -> MenuFacts {
    MenuFacts {
        has_media: true,
        profile: MediaProfile::for_kind(kind),
        playlist_count: 3,
        ..MenuFacts::default()
    }
}

fn state(kind: MediaKind) -> MenuState {
    MenuState {
        facts: facts(kind),
        speed: 1.0,
        ..MenuState::default()
    }
}

fn track(id: i64) -> TrackItem {
    TrackItem {
        id,
        label: format!("track {id}"),
    }
}

fn can(f: MenuFacts) -> Availability {
    f.availability(Platform::Linux)
}

fn menu(s: &MenuState) -> Vec<Entry> {
    context_menu(s, Platform::Windows, &names)
}

fn part(part: MenuPart, s: &MenuState) -> Vec<Entry> {
    menu_part(part, s, Platform::Windows, &names)
}

fn label(entry: &Entry) -> &str {
    match entry {
        Entry::Item { label, .. } | Entry::Submenu { label, .. } => label,
        Entry::Separator => "-",
    }
}

fn labels(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(label).collect()
}

/// The entries of the submenu called `name`, wherever it is.
fn submenu<'a>(entries: &'a [Entry], name: &str) -> &'a [Entry] {
    fn find<'a>(entries: &'a [Entry], name: &str) -> Option<&'a [Entry]> {
        entries.iter().find_map(|e| match e {
            Entry::Submenu { label, items, .. } if label == name => Some(items.as_slice()),
            Entry::Submenu { items, .. } => find(items, name),
            _ => None,
        })
    }
    find(entries, name).unwrap_or_else(|| panic!("no submenu {name}"))
}

/// `(checked, enabled, keys)` of the entry that does `wanted`.
fn item(entries: &[Entry], wanted: &Action) -> Option<(bool, bool, String)> {
    entries.iter().find_map(|e| match e {
        Entry::Item {
            action,
            keys,
            checked,
            enabled,
            ..
        } if action == wanted => {
            let keys: Vec<String> = keys
                .iter()
                .map(|k| k.label(Platform::Windows, &names))
                .collect();
            Some((*checked, *enabled, keys.join(" / ")))
        }
        Entry::Submenu { items, .. } => item(items, wanted),
        _ => None,
    })
}

fn is_enabled(s: &MenuState, action: &Action) -> bool {
    item(&menu(s), action)
        .unwrap_or_else(|| panic!("no {action:?}"))
        .1
}

#[test]
fn the_menu_keeps_its_order_on_every_platform() {
    let s = state(MediaKind::Video);
    let common = [
        "menu_audio",
        "menu_subtitles",
        "menu_playback",
        "menu_video",
        "-",
        "always_on_top",
        "picture_in_picture",
        "menu_cast",
        "-",
        "menu_open",
        "convert",
        "menu_open_recent",
        "menu_settings",
        "menu_about",
    ];
    assert_eq!(labels(&menu(&s)), common);
    let linux = context_menu(&s, Platform::Linux, &names);
    let expected: Vec<&str> = common
        .into_iter()
        .filter(|l| *l != "always_on_top")
        .collect();
    assert_eq!(labels(&linux), expected);
    let mac = context_menu(&s, Platform::MacOs, &names);
    let mac = labels(&mac);
    assert_eq!(mac.len(), common.len());
    assert_eq!((mac[2], mac[3]), ("mac_playback_menu", "mac_video_menu"));
}

#[test]
fn the_transcript_menu_offers_the_targets_and_checks_the_current_one() {
    let texts = |id: &'static str| match id {
        "transcript_same_language" => "Already in {language}",
        other => other,
    };
    let codes: Vec<Action> = TRANSCRIPT_TARGETS
        .iter()
        .map(|code| Action::TranscriptLanguage((*code).to_string()))
        .collect();
    let menu = transcript_language_menu(&texts, "pt", None);
    assert_eq!(menu.len(), codes.len());
    for (i, code) in TRANSCRIPT_TARGETS.iter().enumerate() {
        let (checked, enabled, _) = item(&menu, &codes[i]).expect(code);
        assert_eq!(checked, *code == "pt-BR", "{code}");
        assert!(enabled, "{code}");
    }
    for (target, audio, off, checked) in [
        ("pt-BR", Some("zh"), "zh-Hans", "pt-BR"),
        ("zh", Some("pt"), "pt-BR", "zh-Hans"),
    ] {
        let menu = transcript_language_menu(&texts, target, audio);
        for code in TRANSCRIPT_TARGETS {
            let entry = item(&menu, &Action::TranscriptLanguage(code.into())).unwrap();
            assert_eq!((entry.0, entry.1), (code == checked, code != off), "{code}");
        }
        let at = TRANSCRIPT_TARGETS.iter().position(|c| *c == off).unwrap();
        assert!(
            labels(&menu)[at].starts_with("Already in "),
            "{:?}",
            labels(&menu)
        );
    }
}

#[test]
fn every_transcript_target_has_its_names() {
    for code in TRANSCRIPT_TARGETS {
        assert!(lang::english_name(code).is_some(), "{code}");
        for interface in lang::UI_LANGUAGES {
            let catalog = crate::common::messages::tests::catalog(interface);
            let text = |word: Word| catalog[word.id()].as_str();
            let name = messages::language_name(&text, &canonical_language(code));
            assert!(name.is_some(), "{code} in {interface}");
        }
    }
}

#[test]
fn every_text_of_the_menus_is_in_the_catalogs() {
    let ids = |file: &'static str| -> Vec<&'static str> {
        file.lines()
            .filter_map(|l| Some(l.split_once('=')?.0.trim()))
            .collect()
    };
    let shared = ids(include_str!("../../../shared/i18n/en.toml"));
    let linux = ids(include_str!("../../../linux/i18n/en.toml"));
    let mac = ids(include_str!("../../../macos/i18n/en.toml"));
    for (platform, own) in [
        (Platform::Windows, &Vec::new()),
        (Platform::Linux, &linux),
        (Platform::MacOs, &mac),
    ] {
        for id in text_ids(platform) {
            assert!(
                shared.contains(&id) || own.contains(&id),
                "{platform:?}: {id}"
            );
        }
    }
}

/// The builders ask for nothing that `text_ids` leaves out: an app that hands its texts over relies on it.
#[test]
fn the_list_of_texts_is_complete() {
    use std::cell::RefCell;
    let mut states: Vec<MenuState> = [MediaKind::Video, MediaKind::Audio, MediaKind::Image]
        .into_iter()
        .map(state)
        .collect();
    states.push(MenuState::default());
    let full = |s: &MenuState, n: u8| MenuState {
        facts: MenuFacts {
            is_360: n == 1,
            can_motion: true,
            passthrough: true,
            casting: n == 2,
            ..s.facts
        },
        audio: vec![track(1), track(2)],
        subtitles: vec![track(3), track(4)],
        secondary: SecondaryMenu {
            original: Some(4),
            ..SecondaryMenu::default()
        },
        subtitle_sync: SyncMenu {
            undo: n == 1,
            progress: (n == 2).then_some(5),
            ..SyncMenu::default()
        },
        sub_style: SubStyleMenu {
            shown: true,
            on: true,
            no_encoder: n == 1,
        },
        speech: SpeechMenu {
            run: [
                SpeechRun::Idle,
                SpeechRun::Downloading(1),
                SpeechRun::Generating(1),
            ][usize::from(n)],
            ..SpeechMenu::default()
        },
        translate: TranslateMenu {
            run: if n == 2 {
                TranslateRun::Translating(1)
            } else {
                TranslateRun::Idle
            },
            avail: if n == 1 {
                TranslateAvail::Pictures
            } else {
                TranslateAvail::SameLanguage
            },
            ..TranslateMenu::default()
        },
        ab_loop: [AbLoop::Off, AbLoop::Point(1.0), AbLoop::Range(1.0, 2.0)][usize::from(n)],
        chapters: vec![ChapterItem {
            title: "One".into(),
            start: 0.0,
        }],
        intro: IntroMenu {
            start_at: (n == 1).then_some(3.0),
            ..IntroMenu::default()
        },
        sleep: SleepMenu {
            setting: [
                SleepSetting::Minutes(15),
                SleepSetting::EndOfFile,
                SleepSetting::EndOfPlaylist,
            ][usize::from(n)],
            ..SleepMenu::default()
        },
        motion: n == 1,
        cast: CastMenu {
            searching: n == 1,
            casting: n == 2,
            ..CastMenu::default()
        },
        ..s.clone()
    };
    let pages = [
        GearPage::Root,
        GearPage::Subtitles,
        GearPage::SecondarySubtitles,
        GearPage::Audio,
        GearPage::Chapters,
        GearPage::Sleep,
        GearPage::Speed,
        GearPage::Rotate,
        GearPage::View360,
        GearPage::SlideshowInterval,
    ];
    for platform in Platform::ALL {
        let asked: RefCell<Vec<&'static str>> = RefCell::default();
        let text = |id: &'static str| {
            asked.borrow_mut().push(id);
            names(id)
        };
        for s in states.iter().flat_map(|s| [0, 1, 2].map(|n| full(s, n))) {
            context_menu(&s, platform, &text);
            for page in pages {
                gear_page(page, &s, platform, &text);
            }
        }
        let listed = text_ids(platform);
        for id in asked.into_inner() {
            let word = crate::common::messages::Word::ALL
                .iter()
                .any(|w| w.id() == id);
            assert!(word || listed.contains(&id), "{platform:?}: {id}");
        }
    }
}

#[test]
fn without_a_file_only_what_needs_none_is_on() {
    let none = can(MenuFacts {
        playlist_count: 5,
        ..MenuFacts::default()
    });
    assert!(none.sound_menus && none.playback_menu && none.phone_remote && none.sleep_timer);
    assert!(none.volume && none.panels && none.always_on_top);
    for off in [
        none.video_menu,
        none.subtitles,
        none.speed,
        none.repeat,
        none.shuffle,
        none.playlist,
        none.statistics,
        none.pip,
        none.screenshot,
        none.cast,
        none.view360,
    ] {
        assert!(!off);
    }
}

#[test]
fn the_kind_of_file_decides_the_picture_commands() {
    let video = can(facts(MediaKind::Video));
    let audio = can(facts(MediaKind::Audio));
    let picture = can(facts(MediaKind::Image));
    assert!(video.aspect && video.pip && video.screenshot && video.log_colors && video.fill_screen);
    assert!(!audio.aspect && !audio.pip && !audio.screenshot && !audio.log_colors);
    assert!(!audio.fill_screen && !audio.rotate && !audio.view360 && !audio.subtitles);
    assert!(picture.rotate && picture.zoom && picture.slideshow && picture.image_info);
    assert!(picture.edit && !video.edit && !audio.edit);
    assert!(!picture.log_colors && !picture.sound_menus && !picture.speed && !picture.sleep_timer);
    assert!(audio.sound_menus && audio.video_menu && audio.statistics);
}

#[test]
fn only_a_still_flat_picture_of_a_file_is_edited() {
    let picture = facts(MediaKind::Image);
    assert!(can(picture).edit);
    let still = picture.profile;
    for off in [
        MenuFacts {
            is_360: true,
            ..picture
        },
        MenuFacts {
            loading: true,
            ..picture
        },
        MenuFacts {
            address: true,
            ..picture
        },
        MenuFacts {
            pip: true,
            ..picture
        },
        MenuFacts {
            profile: MediaProfile {
                edit: false,
                ..still
            },
            ..picture
        },
        facts(MediaKind::Model),
        MenuFacts::default(),
    ] {
        assert!(!can(off).edit, "{off:?}");
    }
}

#[test]
fn crop_and_rotation_need_a_flat_settled_picture() {
    let flat = facts(MediaKind::Video);
    let sphere = can(MenuFacts {
        is_360: true,
        ..flat
    });
    let loading = can(MenuFacts {
        loading: true,
        ..flat
    });
    assert!(!sphere.fill_screen && !sphere.rotate && sphere.log_colors && sphere.reset_view);
    assert!(!loading.fill_screen && !loading.rotate && !loading.log_colors && !loading.shuffle);
    assert!(!loading.playlist && loading.aspect && loading.screenshot);
    assert!(!can(flat).reset_view && !sphere.level_horizon);
}

#[test]
fn the_compact_window_has_no_room_for_the_panels() {
    let pip = can(MenuFacts {
        pip: true,
        ..facts(MediaKind::Video)
    });
    assert!(!pip.panels && !pip.playlist && !pip.statistics && !pip.phone_remote);
    assert!(!pip.always_on_top && pip.pip && pip.shuffle);
}

#[test]
fn a_tv_has_no_speed_loop_or_chapters_and_takes_no_address() {
    let on_tv = can(MenuFacts {
        casting: true,
        chapter_count: 2,
        can_repeat_ab: true,
        ..facts(MediaKind::Video)
    });
    assert!(
        !on_tv.repeat_ab && !on_tv.speed && on_tv.chapters && !on_tv.chapter_jump && on_tv.cast
    );
    let address = MenuFacts {
        address: true,
        ..facts(MediaKind::Video)
    };
    assert!(!address.availability(Platform::MacOs).cast);
    assert!(!address.availability(Platform::Linux).cast);
    assert!(address.availability(Platform::Windows).cast);
}

#[test]
fn a_receiver_keeps_the_volume_but_a_mute_can_go() {
    let hdmi = MenuFacts {
        passthrough: true,
        ..facts(MediaKind::Video)
    };
    assert!(!can(hdmi).volume && !can(hdmi).mute);
    assert!(
        can(MenuFacts {
            muted: true,
            ..hdmi
        })
        .mute
    );
}

#[test]
fn a_picture_has_its_own_playback_menu() {
    let mut s = state(MediaKind::Image);
    s.facts.has_next = true;
    s.facts.can_motion = true;
    let m = menu(&s);
    assert_eq!(
        labels(submenu(&m, "menu_playback"))[..5],
        ["acc_previous", "acc_next", "slideshow", "motion_play", "-"]
    );
    assert_eq!(item(&m, &Action::NextFile), Some((false, true, "→".into())));
    assert!(!is_enabled(&s, &Action::PreviousFile));
    s.motion = true;
    assert!(labels(submenu(&menu(&s), "menu_playback")).contains(&"motion_stop"));
    let video = menu(&state(MediaKind::Video));
    assert_eq!(item(&video, &Action::NextFile), None);
    assert_eq!(item(&video, &Action::ImageFit), None);
}

#[test]
fn an_entry_names_only_keys_that_act_on_the_open_file() {
    let video = menu(&state(MediaKind::Video));
    let picture = menu(&state(MediaKind::Image));
    let keys = |m: &[Entry], a| item(m, &a).map(|i| i.2).unwrap_or_default();
    assert_eq!(keys(&video, Action::TogglePip), "I");
    assert_eq!(
        keys(&picture, Action::TogglePip),
        "",
        "I is the information"
    );
    assert_eq!(keys(&picture, Action::ShowImageInfo), "I");
    assert_eq!(keys(&picture, Action::EditPicture), "E");
    assert_eq!(
        keys(&video, Action::DelayValue),
        "key_shift+G / key_shift+H"
    );
    assert_eq!(keys(&video, Action::ResetView), "R");
    assert_eq!(keys(&picture, Action::ResetView), "R", "in its 360 view");
    let rotate = |s: &MenuState| {
        menu(s)
            .iter()
            .find_map(|e| match e {
                Entry::Submenu { items, .. } => items.iter().find_map(|e| match e {
                    Entry::Submenu { label, keys, .. } if label == "menu_rotate" => {
                        Some(keys.len())
                    }
                    _ => None,
                }),
                _ => None,
            })
            .unwrap()
    };
    let mut s = state(MediaKind::Image);
    assert_eq!(rotate(&s), 1);
    s.facts.is_360 = true;
    assert_eq!(rotate(&s), 0, "R resets the view of a sphere");
}

/// The Mac shows one key equivalent beside an entry and drops the others.
#[test]
fn no_entry_of_the_mac_has_two_keys() {
    fn check(entries: &[Entry]) {
        for entry in entries {
            match entry {
                Entry::Item { label, keys, .. } => assert!(keys.len() < 2, "{label}: {keys:?}"),
                // An entry that opens a menu shows none.
                Entry::Submenu { items, .. } => check(items),
                Entry::Separator => {}
            }
        }
    }
    check(&context_menu(
        &MenuState::default(),
        Platform::MacOs,
        &names,
    ));
    for kind in MediaKind::ALL {
        let s = state(kind);
        check(&context_menu(&s, Platform::MacOs, &names));
        check(&menu_part(
            MenuPart::AudioOptions,
            &s,
            Platform::MacOs,
            &names,
        ));
    }
}

#[test]
fn on_the_mac_a_menu_names_only_the_keys_of_the_menu_bar() {
    let keys = |kind, wanted: &Action| {
        let m = context_menu(&state(kind), Platform::MacOs, &names);
        item(&m, wanted).map(|i| i.2)
    };
    assert_eq!(
        keys(MediaKind::Image, &Action::ToggleSlideshow).as_deref(),
        Some("")
    );
    assert_eq!(
        keys(MediaKind::Video, &Action::ToggleClearerDialogue).as_deref(),
        Some("")
    );
    let screenshot = keys(MediaKind::Video, &Action::Screenshot).unwrap();
    assert!(screenshot.ends_with('S'));
    let mark = keys(MediaKind::Video, &Action::MarkIntroStart).unwrap();
    assert!(mark.ends_with('X'));
}

#[test]
fn chapters_show_their_start_and_wait_while_a_tv_plays() {
    let mut s = state(MediaKind::Video);
    assert!(!labels(submenu(&menu(&s), "menu_playback")).contains(&"acc_chapters"));
    s.chapters = vec![
        ChapterItem {
            title: "Opening".into(),
            start: 0.0,
        },
        ChapterItem {
            title: String::new(),
            start: 65.0,
        },
    ];
    s.chapter_current = Some(1);
    let list = part(MenuPart::Chapters, &s);
    assert_eq!(labels(&list), ["Chapter 1: Opening", "Chapter 2"]);
    assert!(
        matches!(&list[1], Entry::Item { detail: Some(d), checked: true, enabled: true, .. } if d == "01:05")
    );
    s.facts.casting = true;
    assert!(!is_enabled(&s, &Action::Chapter(0)));
}

#[test]
fn the_second_subtitle_needs_another_track() {
    let mut s = state(MediaKind::Video);
    s.subtitles = vec![track(3)];
    s.subtitle_current = Some(3);
    assert!(!gear_page_applies(
        GearPage::SecondarySubtitles,
        &s,
        Platform::Linux
    ));
    s.subtitles.push(track(4));
    s.secondary = SecondaryMenu {
        current: Some(4),
        original: Some(4),
        delay: 0.05,
        position: Some(87),
    };
    assert!(gear_page_applies(
        GearPage::SecondarySubtitles,
        &s,
        Platform::Linux
    ));
    let m = menu(&s);
    let second = submenu(&m, "second_subtitle");
    assert_eq!(item(second, &Action::SecondarySubtitle(Some(3))), None);
    assert!(item(second, &Action::ShowOriginalSubtitle(4)).unwrap().0);
    assert!(item(second, &Action::SecondaryDelay(None)).unwrap().1);
    assert!(item(second, &Action::SecondaryPosition(82)).unwrap().1);
    assert!(!item(second, &Action::SecondaryPosition(87)).unwrap().1);
}

/// The `(label, checked)` of the entries, and that all of them can be used.
fn choices(entries: &[Entry]) -> Vec<(&str, bool)> {
    entries
        .iter()
        .map(|e| match e {
            Entry::Item {
                label,
                checked,
                enabled: true,
                ..
            } => (label.as_str(), *checked),
            other => panic!("not a choice: {other:?}"),
        })
        .collect()
}

#[test]
fn the_sound_goes_to_the_default_device_or_to_the_chosen_one() {
    let device = |name: &str, description: &str| AudioDevice {
        name: name.into(),
        description: description.into(),
    };
    let mut s = state(MediaKind::Video);
    s.audio_devices = vec![
        device("auto", "Autoselect"),
        device("hdmi", "TV"),
        device("usb", "Headphones"),
    ];
    let m = menu(&s);
    assert_eq!(
        choices(submenu(&m, "menu_output_device")),
        [
            ("windows_default", true),
            ("TV", false),
            ("Headphones", false)
        ]
    );
    s.audio_device = Some("usb".into());
    let m = context_menu(&s, Platform::Linux, &names);
    let list = submenu(&m, "menu_output_device");
    assert_eq!(
        choices(list),
        [
            ("output_device_default", false),
            ("TV", false),
            ("Headphones", true)
        ]
    );
    assert!(
        item(list, &Action::OutputDevice(Some("usb".into())))
            .unwrap()
            .0
    );
}

#[test]
fn the_spoken_language_is_found_out_or_chosen() {
    let mut s = state(MediaKind::Video);
    let checked = |s: &MenuState| -> Vec<String> {
        let m = menu(s);
        let list = choices(submenu(&m, "menu_speech_language"));
        assert_eq!(list.len(), 1 + PREFERRED_LANGUAGES.len());
        assert_eq!(list[0].0, "speech_language_auto");
        let on = list.into_iter().filter(|(_, on)| *on);
        on.map(|(label, _)| label.to_string()).collect()
    };
    assert_eq!(checked(&s), ["speech_language_auto"]);
    let code = PREFERRED_LANGUAGES[1];
    s.speech.language = Some(code.into());
    assert_eq!(checked(&s).len(), 1);
    assert!(
        item(&menu(&s), &Action::SpokenLanguage(Some(code.into())))
            .unwrap()
            .0
    );
}

#[test]
fn the_choice_of_the_spoken_language_is_also_a_menu_of_its_own() {
    let mut s = state(MediaKind::Video);
    let code = PREFERRED_LANGUAGES[2];
    s.speech.language = Some(code.into());
    let alone = spoken_language_menu(Some(code), Platform::Windows, &names);
    assert_eq!(alone, submenu(&menu(&s), "menu_speech_language"));
}

#[test]
fn the_appearance_shows_size_background_and_the_kept_style() {
    let mut s = state(MediaKind::Video);
    let style = |s: &MenuState| item(&menu(s), &Action::ToggleKeepSubStyle);
    let checked = |s: &MenuState, a: &Action| item(&menu(s), a).unwrap().0;
    assert_eq!(style(&s), None, "only for subtitles that carry a style");
    assert!(!checked(&s, &Action::ToggleSubtitleBackground));
    for (size, _) in SUBTITLE_SIZES {
        s.subtitle_size = size;
        for (other, _) in SUBTITLE_SIZES {
            assert_eq!(checked(&s, &Action::SubtitleSize(other)), other == size);
        }
    }
    s.subtitle_background = true;
    assert!(checked(&s, &Action::ToggleSubtitleBackground));
    s.sub_style.shown = true;
    assert_eq!(style(&s).map(|i| (i.0, i.1)), Some((false, true)));
    s.sub_style.on = true;
    assert_eq!(style(&s).map(|i| (i.0, i.1)), Some((true, true)));
    s.sub_style.no_encoder = true;
    assert_eq!(style(&s).map(|i| (i.0, i.1)), Some((false, false)));
    let m = menu(&s);
    assert!(labels(submenu(&m, "subtitle_appearance")).contains(&"menu_keep_sub_style_no_encoder"));
}

#[test]
fn the_360_menu_checks_the_mode_and_the_horizon() {
    let mut s = state(MediaKind::Video);
    for (chosen, _) in PROJECTIONS {
        s.projection = chosen;
        let list = part(MenuPart::Projection, &s);
        for (mode, _) in PROJECTIONS {
            let entry = item(&list, &Action::Projection(mode)).unwrap();
            assert_eq!((entry.0, entry.1), (mode == chosen, true));
        }
    }
    s.level_horizon = true;
    let level = |s: &MenuState| {
        let i = item(&menu(s), &Action::ToggleLevelHorizon).unwrap();
        (i.0, i.1)
    };
    assert_eq!(level(&s), (true, false), "a flat picture has no horizon");
    s.facts.is_360 = true;
    assert_eq!(level(&s), (true, false), "nor one without motion data");
    s.facts.can_level = true;
    assert_eq!(level(&s), (true, true));
    s.level_horizon = false;
    assert_eq!(level(&s), (false, true));
}

#[test]
fn the_phone_remote_and_the_clearer_dialogue_show_whether_they_are_on() {
    let mut s = state(MediaKind::Video);
    let entry = |s: &MenuState, a: &Action| item(&menu(s), a).map(|i| (i.0, i.1));
    for on in [false, true] {
        s.remote_on = on;
        s.clearer_dialogue = on;
        assert_eq!(entry(&s, &Action::PhoneRemote), Some((on, true)));
        assert_eq!(entry(&s, &Action::ToggleClearerDialogue), Some((on, true)));
    }
    s.facts.pip = true;
    assert_eq!(entry(&s, &Action::PhoneRemote), Some((true, false)));
    // Both are there with nothing open: they are kept for the next file.
    let empty = MenuState::default();
    assert_eq!(entry(&empty, &Action::PhoneRemote), Some((false, true)));
    assert_eq!(
        entry(&empty, &Action::ToggleClearerDialogue),
        Some((false, true))
    );
}

#[test]
fn a_delay_can_be_reset_only_when_there_is_one() {
    let mut s = state(MediaKind::Video);
    s.audio = vec![track(1)];
    assert!(!is_enabled(&s, &Action::ResetAudioDelay));
    assert!(!is_enabled(&s, &Action::ResetSubtitleDelay));
    s.audio_delay = -0.05;
    s.subtitle_delay = 0.1;
    assert!(is_enabled(&s, &Action::ResetAudioDelay));
    assert!(is_enabled(&s, &Action::ResetSubtitleDelay));
    let m = menu(&s);
    assert_eq!(labels(submenu(&m, "delay +100 ms"))[2], "reset_delay");
    assert!(labels(submenu(&m, "menu_audio")).contains(&"delay \u{2212}50 ms"));
    for step in [-100, 100] {
        assert!(is_enabled(&s, &Action::SubtitleDelay(step)));
    }
    s.facts.has_media = false;
    assert!(!is_enabled(&s, &Action::ResetAudioDelay));
}

#[test]
fn the_alignment_can_start_be_cancelled_and_be_undone() {
    let mut s = state(MediaKind::Video);
    let line = |s: &MenuState, a: &Action| {
        let list = part(MenuPart::Subtitles, s);
        let on = item(&list, a)?.1;
        let label = list.iter().find_map(|e| match e {
            Entry::Item { action, label, .. } if action == a => Some(label.clone()),
            _ => None,
        });
        label.map(|label| (label, on))
    };
    let start = Action::SubtitleSync;
    let is = |label: &str, on| Some((label.to_string(), on));
    assert_eq!(line(&s, &start), is("subtitle_sync_audio", false));
    s.subtitle_sync.enabled = true;
    assert_eq!(line(&s, &start), is("subtitle_sync_audio", true));
    s.subtitle_sync.progress = Some(12);
    assert_eq!(line(&s, &start), is("stop 12", true));
    s.subtitle_sync.undo = true;
    assert_eq!(line(&s, &start), None);
    let undo = Action::UndoSubtitleSync;
    assert_eq!(line(&s, &undo), is("subtitle_sync_undo", true));
}

#[test]
fn a_run_can_be_stopped_and_says_how_far_it_is() {
    let mut s = state(MediaKind::Video);
    assert!(!is_enabled(&s, &Action::SpeechToggle));
    s.speech.run = SpeechRun::Generating(40);
    s.translate.run = TranslateRun::Translating(7);
    s.subtitle_sync.progress = Some(3);
    let list = part(MenuPart::Subtitles, &s);
    for (action, text) in [
        (Action::SpeechToggle, "stop 40"),
        (Action::TranslateToggle, "stop 7"),
        (Action::SubtitleSync, "stop 3"),
    ] {
        assert!(labels(&list).contains(&text));
        assert_eq!(item(&list, &action).map(|i| i.1), Some(true));
    }
}

#[test]
fn a_translation_that_cannot_start_says_why() {
    let mut s = state(MediaKind::Video);
    for (avail, text, on) in [
        (TranslateAvail::Ready, "menu_translate", true),
        (TranslateAvail::NoSubtitle, "menu_translate", false),
        (TranslateAvail::SameLanguage, "menu_translate_same", false),
        (TranslateAvail::Pictures, "menu_translate_pictures", false),
    ] {
        s.translate.avail = avail;
        let list = part(MenuPart::Subtitles, &s);
        assert_eq!(label(list.last().unwrap()), text);
        assert_eq!(item(&list, &Action::TranslateToggle).unwrap().1, on);
    }
}

#[test]
fn the_sleep_menu_shows_what_is_left_and_what_the_system_allows() {
    let mut s = state(MediaKind::Video);
    s.sleep.setting = SleepSetting::Minutes(30);
    s.sleep.minutes_left = Some(12);
    let m = menu(&s);
    let list = submenu(&m, "sleep: stops in 12 min");
    assert!(
        item(list, &Action::SleepSetting(SleepSetting::Minutes(30)))
            .unwrap()
            .0
    );
    assert!(item(list, &Action::SleepAction(SleepAction::Shutdown)).is_some());
    s.sleep.can_shutdown = false;
    let list = part(MenuPart::Sleep, &s);
    assert!(item(&list, &Action::SleepAction(SleepAction::Shutdown)).is_none());
    assert!(item(&list, &Action::SleepAction(SleepAction::Suspend)).is_some());
}

#[test]
fn the_intro_end_can_be_marked_after_its_start() {
    let mut s = state(MediaKind::Video);
    s.intro.can_mark = true;
    assert!(is_enabled(&s, &Action::MarkIntroStart) && !is_enabled(&s, &Action::MarkIntroEnd));
    s.intro.start_at = Some(65.0);
    let m = menu(&s);
    assert!(labels(submenu(&m, "menu_intro")).contains(&"end, from 01:05"));
    assert!(is_enabled(&s, &Action::MarkIntroEnd) && !is_enabled(&s, &Action::ClearIntro));
}

#[test]
fn the_a_b_entry_says_what_the_next_press_does() {
    let mut s = state(MediaKind::Video);
    s.facts.can_repeat_ab = true;
    for (state, text, checked) in [
        (AbLoop::Off, "menu_repeat_ab", false),
        (AbLoop::Point(1.0), "menu_set_point_b", true),
        (AbLoop::Range(1.0, 2.0), "menu_clear_ab", true),
    ] {
        s.ab_loop = state;
        let m = menu(&s);
        assert!(labels(submenu(&m, "menu_playback")).contains(&text));
        assert_eq!(item(&m, &Action::RepeatAb).unwrap().0, checked);
    }
}

#[test]
fn recent_files_are_listed_only_while_they_are_remembered() {
    let mut s = MenuState {
        recent: (0..12)
            .map(|i| RecentItem {
                path: format!("/v/{i}.mp4").into(),
                title: format!("{i}.mp4"),
            })
            .collect(),
        remember_recent: true,
        ..MenuState::default()
    };
    let list = part(MenuPart::Recent, &s);
    assert_eq!(list.len(), crate::settings::choices::RECENT_MENU_LIMIT + 2);
    s.remember_recent = false;
    let list = part(MenuPart::Recent, &s);
    assert_eq!(labels(&list), ["clear_recent"]);
    assert!(!item(&list, &Action::ClearRecent).unwrap().1);
}

#[test]
fn the_cast_list_offers_the_tvs_or_the_way_to_stop() {
    let mut c = CastMenu::default();
    let list = |c: &CastMenu| cast_menu(c, Platform::Linux, &names);
    assert_eq!(
        labels(&list(&c)),
        ["menu_cast_none", "-", "menu_cast_search"]
    );
    // Nothing looked for a TV yet: the list does not say that there is none.
    c.never_searched = true;
    assert_eq!(labels(&list(&c)), ["menu_cast_find"]);
    assert!(item(&list(&c), &Action::CastSearch).unwrap().1);
    c.searching = true;
    assert_eq!(labels(&list(&c))[2], "menu_cast_searching");
    c = CastMenu::default();
    c.devices = vec![CastDeviceItem {
        id: 7,
        name: "Sala".into(),
        model: "LG".into(),
    }];
    c.searching = true;
    let entries = list(&c);
    assert!(
        matches!(&entries[0], Entry::Item { action: Action::CastTo(7), detail: Some(d), .. } if d == "LG")
    );
    assert!(!item(&entries, &Action::CastSearch).unwrap().1);
    c.casting = true;
    assert_eq!(label(&list(&c)[0]), "menu_cast_stop");
}

#[test]
fn zoom_and_log_colours_check_what_is_shown() {
    let mut s = state(MediaKind::Image);
    let checked = |s: &MenuState, a: &Action| item(&menu(s), a).unwrap().0;
    assert!(checked(&s, &Action::ImageFit));
    s.image_view = Some(ImageViewState {
        scale: 1.0,
        fit: false,
        pannable: false,
    });
    assert!(!checked(&s, &Action::ImageFit) && checked(&s, &Action::ImageActualSize));
    let mut v = state(MediaKind::Video);
    let format = LogColors::Profile(LogProfile::ALL[0]);
    assert!(checked(&v, &Action::LogColors(LogColors::Off)));
    v.log_colors = format.clone();
    assert!(checked(&v, &Action::LogColors(format)) && !checked(&v, &Action::LoadLut));
}

fn page(p: GearPage, s: &MenuState) -> Vec<(String, bool, String)> {
    gear_page(p, s, Platform::Linux, &names)
        .1
        .into_iter()
        .map(|r| {
            let value = match r.kind {
                GearRowKind::Page { value, .. } => value,
                GearRowKind::Action { checked, .. } => checked.to_string(),
                GearRowKind::Divider => "-".into(),
            };
            (r.label, r.enabled, value)
        })
        .collect()
}

#[test]
fn the_root_of_the_gear_sums_up_the_file() {
    let mut s = state(MediaKind::Video);
    s.speed = 1.5;
    s.audio = vec![track(1)];
    s.sleep.setting = SleepSetting::Minutes(30);
    s.sleep.minutes_left = Some(4);
    let row = |label: &str, on, value: &str| (label.to_string(), on, value.to_string());
    assert_eq!(
        page(GearPage::Root, &s),
        [
            row("menu_speed", true, "1.5x"),
            row("menu_subtitles", true, "subtitles_none"),
            row("menu_sleep_timer", true, "4 min"),
        ]
    );
    s.audio.push(track(2));
    s.audio_current = Some(2);
    s.chapters = vec![ChapterItem {
        title: "Opening".into(),
        start: 0.0,
    }];
    s.chapter_current = Some(0);
    let rows = page(GearPage::Root, &s);
    assert_eq!(rows[2], row("menu_audio", true, "track 2"));
    assert_eq!(rows[3], row("acc_chapters", true, "Chapter 1: Opening"));
    assert_eq!(
        page(GearPage::Root, &state(MediaKind::Image))
            .iter()
            .map(|r| r.0.as_str())
            .collect::<Vec<_>>(),
        ["menu_rotate", "menu_360", "setting_slideshow_interval"]
    );
}

#[test]
fn the_subtitles_page_offers_the_generation_to_a_file_without_subtitles() {
    let offer = |s: &MenuState| {
        gear_page(GearPage::Subtitles, s, Platform::Linux, &names)
            .1
            .into_iter()
            .find(|row| row.key() == Some(GearRowKey::GenerateSubtitles))
            .map(|row| (row.label.clone(), row.is_interactive()))
    };
    let mut s = state(MediaKind::Video);
    s.subtitles.clear();
    s.subtitle_current = None;
    s.speech.can_generate = false;
    assert_eq!(offer(&s), None);
    s.speech.can_generate = true;
    assert_eq!(offer(&s), Some(("menu_speech_generate".into(), true)));
    s.subtitles = vec![track(3)];
    assert_eq!(offer(&s), None);
    // The generated track is there while the run goes on: the row stays to stop it.
    s.speech.run = SpeechRun::Generating(40);
    assert_eq!(offer(&s).map(|row| row.1), Some(true));
}

#[test]
fn every_gear_page_goes_back_and_gives_way_when_it_is_empty() {
    let s = state(MediaKind::Video);
    let applies = |p, s: &MenuState| gear_page_applies(p, s, Platform::MacOs);
    assert_eq!(GearPage::Root.parent(), None);
    assert_eq!(
        GearPage::SecondarySubtitles.parent(),
        Some(GearPage::Subtitles)
    );
    assert_eq!(GearPage::Sleep.parent(), Some(GearPage::Root));
    assert!(!applies(GearPage::Audio, &s) && !applies(GearPage::Chapters, &s));
    assert!(applies(GearPage::Speed, &s) && applies(GearPage::Rotate, &s));
    let intervals = page(GearPage::SlideshowInterval, &{
        let mut p = state(MediaKind::Image);
        p.slideshow_interval_secs = 7;
        p
    });
    assert!(intervals.contains(&("7 s".into(), true, "true".into())));
}

fn model() -> MenuState {
    let mut s = state(MediaKind::Model);
    s.facts.has_previous = true;
    s.facts.has_next = true;
    s.facts.model = Some(ModelViewState {
        wireframe: false,
        auto_rotate: true,
        layers: crate::model3d::ModelLayers::NONE,
        available: crate::model3d::ModelLayers::NONE,
        triangles: true,
    });
    s
}

#[test]
fn a_model_has_a_menu_of_its_own() {
    let playback = ["acc_previous", "acc_next", "-", "playlist_title"];
    let view = [
        "reset_view",
        "model_auto_rotate",
        "model_wireframe",
        "image_info",
    ];
    let last = [
        "menu_open",
        "menu_open_recent",
        "menu_settings",
        "menu_about",
    ];
    for platform in Platform::ALL {
        let menu = context_menu(&model(), platform, &names);
        let mac = platform == Platform::MacOs;
        let linux = platform == Platform::Linux;
        let title = if mac {
            "mac_playback_menu"
        } else {
            "menu_playback"
        };
        let mut wanted = vec![title, "model_files", "-"];
        if !linux {
            wanted.extend(["always_on_top", "-"]);
        }
        wanted.extend(last);
        if mac {
            let recent = wanted
                .iter()
                .position(|l| *l == "menu_open_recent")
                .unwrap();
            wanted[recent] = "mac_open_recent";
        }
        assert_eq!(labels(&menu), wanted, "{platform:?}");
        let files = labels(submenu(&menu, title));
        assert_eq!(files[..4], playback);
        // A model is part of the folder's playlist and the phone can step through it: on the three apps.
        assert_eq!(files[4..], ["menu_shuffle", "remote_menu"], "{platform:?}");
        assert!(
            item(&menu, &Action::ToggleShuffle).is_some(),
            "{platform:?}"
        );
        assert!(item(&menu, &Action::PhoneRemote).is_some(), "{platform:?}");
        assert_eq!(labels(submenu(&menu, "model_files")), view);
        let on: Vec<_> = [
            Action::ModelResetView,
            Action::ToggleTurntable,
            Action::ToggleWireframe,
            Action::ShowImageInfo,
            Action::OpenPlaylist,
            Action::PreviousFile,
        ]
        .iter()
        .map(|a| item(&menu, a).map(|i| (i.0, i.1)).unwrap())
        .collect();
        assert_eq!(on[1], (true, true));
        assert!(on.iter().all(|i| i.1) && !on[2].0);
    }
    let menu = menu(&model());
    let key = |a: &Action| item(&menu, a).unwrap().2;
    assert_eq!(key(&Action::ToggleWireframe), "W");
    assert_eq!(key(&Action::ShowImageInfo), "I");
}

#[test]
fn the_wireframe_and_the_layers_need_what_they_act_on() {
    let mut facts = model().facts;
    let can = facts.availability(Platform::MacOs);
    assert!(can.model && can.model_wireframe && !can.model_layers);
    let view = facts.model.as_mut().unwrap();
    view.triangles = false;
    view.available = crate::model3d::ModelLayers::ALL;
    let can = facts.availability(Platform::MacOs);
    assert!(can.model && !can.model_wireframe && can.model_layers);
    facts.has_media = false;
    let can = facts.availability(Platform::MacOs);
    assert!(!can.model && !can.model_wireframe && !can.model_layers);
}

#[test]
fn the_wireframe_entry_is_off_for_a_cloud() {
    let mut s = model();
    s.facts.model.as_mut().unwrap().triangles = false;
    let menu = menu(&s);
    assert!(!item(&menu, &Action::ToggleWireframe).unwrap().1);
    assert!(item(&menu, &Action::ToggleTurntable).unwrap().1);
}

#[test]
fn a_model_plays_nothing_and_has_no_gear() {
    let s = model();
    let can = can(s.facts);
    assert!(can.model && can.image_info && can.shuffle);
    assert!(!can.repeat && !can.statistics && !can.sound_menus && !can.speed && !can.cast);
    assert!(!facts_of_video().model);
    assert!(page(GearPage::Root, &s).is_empty());
}

/// A model that has colour and metal, with the colour on and the metal off.
fn model_with_layers() -> MenuState {
    use crate::model3d::{ModelLayer, ModelLayers};
    let mut s = model();
    let view = s.facts.model.as_mut().unwrap();
    view.available = ModelLayers::only(ModelLayer::Color).with(ModelLayer::Metal);
    view.layers = ModelLayers::only(ModelLayer::Color);
    s
}

#[test]
fn the_layers_a_model_has_are_a_submenu_of_its_group_and_a_page_of_the_gear() {
    use crate::model3d::ModelLayer;
    let on = |layer| Action::ToggleModelLayer(layer);
    for platform in Platform::ALL {
        let menu = context_menu(&model_with_layers(), platform, &names);
        assert_eq!(
            labels(submenu(&menu, "model_files")),
            [
                "reset_view",
                "model_auto_rotate",
                "model_wireframe",
                "model_layers",
                "image_info"
            ],
            "{platform:?}"
        );
        assert_eq!(
            labels(submenu(&menu, "model_layers")),
            ["model_layer_color", "model_layer_metal"]
        );
        let color = item(&menu, &on(ModelLayer::Color)).unwrap();
        let metal = item(&menu, &on(ModelLayer::Metal)).unwrap();
        assert_eq!((color.0, color.1), (true, true));
        assert_eq!((metal.0, metal.1), (false, true));
        // The layers the file lacks are not offered.
        assert!(item(&menu, &on(ModelLayer::Glow)).is_none());
    }
    let menu = menu(&model_with_layers());
    assert_eq!(item(&menu, &on(ModelLayer::Color)).unwrap().2, "1");
    assert_eq!(item(&menu, &on(ModelLayer::Metal)).unwrap().2, "3");
    // A file with none has no submenu, and a gear with nothing to list.
    let bare = menu_of_bare_model();
    assert!(!labels(submenu(&bare, "model_files")).contains(&"model_layers"));
    assert!(page(GearPage::Root, &model()).is_empty());
    // The root of the gear is the same check rows, and a row is known by its layer.
    let (title, rows) = gear_page(
        GearPage::Root,
        &model_with_layers(),
        Platform::Windows,
        &names,
    );
    assert_eq!(title, None);
    let rows: Vec<_> = rows
        .iter()
        .map(|r| (r.label.as_str(), r.checked(), r.key(), r.is_interactive()))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "model_layer_color",
                Some(true),
                Some(GearRowKey::ModelLayer(ModelLayer::Color)),
                true
            ),
            (
                "model_layer_metal",
                Some(false),
                Some(GearRowKey::ModelLayer(ModelLayer::Metal)),
                true
            ),
        ]
    );
    assert!(gear_page_applies(
        GearPage::Root,
        &model_with_layers(),
        Platform::Windows
    ));
}

fn menu_of_bare_model() -> Vec<Entry> {
    menu(&model())
}

fn facts_of_video() -> Availability {
    can(facts(MediaKind::Video))
}

#[test]
fn convert_stands_after_open() {
    let states = [MediaKind::Video, MediaKind::Audio, MediaKind::Image]
        .map(state)
        .into_iter()
        .chain([MenuState::default()]);
    for s in states {
        for platform in Platform::ALL {
            let entries = context_menu(&s, platform, &names);
            let shown = labels(&entries);
            let open = shown.iter().position(|l| *l == "menu_open").unwrap();
            assert_eq!(shown[open + 1], "convert", "{platform:?}");
            assert_eq!(
                item(&entries, &Action::Convert),
                Some((false, true, String::new()))
            );
        }
    }
}

#[test]
fn the_compact_window_greys_convert() {
    let mut s = state(MediaKind::Video);
    s.facts.pip = true;
    let greyed = Some((false, false, String::new()));
    assert_eq!(item(&menu(&s), &Action::Convert), greyed);
}

#[test]
fn a_model_has_no_convert() {
    let s = state(MediaKind::Model);
    assert_eq!(item(&menu(&s), &Action::Convert), None);
}

fn transcript_entry(s: &MenuState) -> Option<Entry> {
    menu(s).into_iter().find(|entry| {
        matches!(
            entry,
            Entry::Item {
                action: Action::ToggleTranscript,
                ..
            }
        )
    })
}

#[test]
fn the_menu_offers_the_transcript_for_audio_only() {
    let mut audio = state(MediaKind::Audio);
    assert_eq!(
        transcript_entry(&audio),
        Some(Entry::check(
            Action::ToggleTranscript,
            "transcript".to_owned(),
            false,
            true
        ))
    );
    audio.facts.transcript_open = true;
    assert!(matches!(
        transcript_entry(&audio),
        Some(Entry::Item { checked: true, .. })
    ));
    audio.facts.has_media = false;
    assert_eq!(transcript_entry(&audio), None);
    for kind in [MediaKind::Video, MediaKind::Image, MediaKind::Model] {
        let other = state(kind);
        assert_eq!(transcript_entry(&other), None, "{kind:?}");
    }
}

#[test]
fn gear_deps_differ_when_the_sleep_timer_changes() {
    let deps = GearDeps {
        speed: 1.0,
        audio: Some(1),
        subtitle: None,
        secondary: None,
        original: None,
        speech: SpeechMenu::default(),
        chapter: None,
        sleep: SleepMenu::default(),
        casting: false,
        rotation: 0,
        projection: None,
        is_360: false,
        slideshow_interval_secs: 5,
        model_layers: None,
    };
    assert_eq!(deps, deps.clone());
    let mut timer = deps.clone();
    timer.sleep.setting = SleepSetting::Minutes(30);
    assert_ne!(deps, timer);
    let mut original = deps.clone();
    original.original = Some(3);
    assert_ne!(deps, original);
}
