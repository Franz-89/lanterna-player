//! The chapter list, the Log colors check and when the Playback submenu is open.

use super::*;

fn chaptered() -> MenuState {
    MenuState {
        chapters: vec![
            (0, "Chapter 01".into(), 0.0),
            (1, "Opening".into(), 75.0),
            (2, "".into(), 3661.0),
        ],
        chapter_current: Some(1),
        ..state()
    }
}

fn playback(entries: &[Entry]) -> &Entry {
    submenu_with(entries, i18n::menu_playback())
}

#[test]
fn playback_lists_the_chapters_with_their_times_and_checks_the_current_one() {
    let entries = build(&chaptered());
    let list = submenu_with(items(playback(&entries)), i18n::text(Key::AccChapters));
    let expected = |index: usize, title: &str, secs: f64| {
        i18n::menu_keys(
            &i18n::chapter(index, title),
            &crate::platform::util::fmt_time(secs),
        )
    };
    assert_eq!(
        labels(list),
        vec![
            expected(0, "", 0.0),
            expected(1, "Opening", 75.0),
            expected(2, "", 3661.0),
        ]
    );
    assert_eq!(checked_labels(list), vec![expected(1, "Opening", 75.0)]);
    assert!(matches!(
        &items(list)[1],
        Entry::Item {
            action: Action::Chapter(1),
            radio: true,
            enabled: true,
            ..
        }
    ));
}

#[test]
fn the_chapter_list_is_left_out_without_chapters() {
    let entries = build(&state());
    assert!(!items(playback(&entries)).iter().any(|e| matches!(
        e, Entry::Submenu { label, .. } if label == i18n::text(Key::AccChapters)
    )));
}

#[test]
fn the_chapters_are_disabled_while_casting() {
    let mut s = chaptered();
    s.cast.casting = true;
    let entries = build(&s);
    let list = submenu_with(items(playback(&entries)), i18n::text(Key::AccChapters));
    assert!(
        items(list)
            .iter()
            .all(|e| matches!(e, Entry::Item { enabled: false, .. }))
    );
}

#[test]
fn load_lut_is_checked_while_a_table_is_active() {
    use lanterna_core::media::log_video::LogColors;
    let mut s = state();
    s.profile = MediaProfile::default();
    let lut = |s: &MenuState| {
        let entries = build(s);
        let video = submenu_with(&entries, i18n::menu_video());
        let colors = submenu_with(items(video), i18n::text(Key::MenuLogColors));
        items(colors)
            .iter()
            .find_map(|e| match e {
                Entry::Item {
                    action: Action::LoadLut,
                    checked,
                    radio,
                    ..
                } => Some((*checked, *radio)),
                _ => None,
            })
            .expect("Load LUT entry")
    };
    assert_eq!(lut(&s), (false, false));
    s.log_colors = LogColors::Lut("/tmp/a.cube".into());
    assert_eq!(lut(&s), (true, false));
}

#[test]
fn playback_stays_open_without_a_file_except_in_picture_in_picture() {
    let closed = build(&MenuState::default());
    assert!(matches!(
        playback(&closed),
        Entry::Submenu { enabled: true, .. }
    ));
    let pip = build(&MenuState {
        pip: true,
        ..MenuState::default()
    });
    assert!(matches!(
        playback(&pip),
        Entry::Submenu { enabled: false, .. }
    ));
    let playing = build(&MenuState {
        pip: true,
        ..state()
    });
    assert!(matches!(
        playback(&playing),
        Entry::Submenu { enabled: true, .. }
    ));
}
