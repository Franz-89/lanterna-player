use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::*;
use crate::convert::{
    Choice, Destination, Failure, Format, Group, Kind, Loss, Phase, Progress, Quality, Refusal,
    Size, Summary, View, Warning,
};
use crate::panels::tests::{set_language, setting, t, t_in};
use crate::panels::text::text_ids;
use crate::panels::{PanelKey, playlist::PlaylistPanel};
use crate::settings::ui_language::UI_LANGUAGES;
use crate::theme::{SETTINGS_HEADER_H, SETTINGS_PAD, SETTINGS_W};

const HEIGHT: f32 = 700.0;

/// A stand-in for the text engine: lines of a fixed number of characters.
fn note_height(text: &str, width: f32) -> f32 {
    let per_line = (width / 7.0).max(1.0) as usize;
    text.chars().count().div_ceil(per_line).max(1) as f32 * 16.0
}

fn texts() -> PanelTexts {
    set_language("en");
    PanelTexts {
        text: t,
        note_height: Rc::new(note_height),
        setting: setting(),
    }
}

fn group(kind: Kind, count: usize, format: Format) -> Group {
    Group {
        kind,
        count,
        formats: Format::all_for(kind).to_vec(),
        choice: Choice {
            format,
            quality: Quality::High,
            size: Default::default(),
        },
        waiting: false,
        copied: 0,
    }
}

fn choosing() -> View {
    View {
        phase: Phase::Choosing,
        groups: vec![
            group(Kind::Audio, 45, Format::Mp3),
            group(Kind::Picture, 2, Format::Jpg),
            group(Kind::Video, 1, Format::Mp4),
        ],
        destination: Destination::Beside,
        warnings: vec![Warning {
            loss: Loss::Cover,
            files: 3,
        }],
        can_start: true,
        ready: true,
        needs_folder: false,
        scanning: false,
    }
}

fn in_phase(phase: Phase) -> View {
    View {
        phase,
        warnings: Vec::new(),
        can_start: false,
        ..choosing()
    }
}

fn running(done: usize) -> View {
    in_phase(Phase::Running(Progress {
        done,
        total: 48,
        share: done as f32 / 48.0,
        current: Some(PathBuf::from("music/Evening song.flac")),
    }))
}

fn summary() -> Summary {
    Summary {
        made: vec![
            PathBuf::from("music/one.wav"),
            PathBuf::from("music/two.wav"),
        ],
        failed: vec![
            (PathBuf::from("music/broken.mp3"), Failure::Missing),
            (
                PathBuf::from("music/mute.mp4"),
                Failure::Refused(Refusal::NoSound),
            ),
        ],
        ..Summary::default()
    }
}

fn done(summary: Summary) -> View {
    in_phase(Phase::Done(summary))
}

fn panel(view: View) -> ConvertPanel {
    ConvertPanel::new(view, SETTINGS_W, HEIGHT, texts())
}

fn part(panel: &ConvertPanel, part: Part) -> PartView {
    panel
        .parts()
        .into_iter()
        .find(|p| p.part == part)
        .unwrap_or_else(|| panic!("no {part:?}"))
}

fn ids(panel: &ConvertPanel) -> Vec<Part> {
    panel.parts().iter().map(|p| p.part).collect()
}

fn shown(panel: &ConvertPanel) -> Vec<String> {
    panel.blocks().into_iter().map(|b| b.text).collect()
}

fn says(panel: &ConvertPanel, text: &str) -> usize {
    shown(panel).iter().filter(|t| *t == text).count()
}

fn tab(panel: &mut ConvertPanel) {
    panel.key(PanelKey::Tab { backwards: false });
}

#[test]
fn formats_wrap_and_stay_inside_at_the_minimum_width() {
    let width = PlaylistPanel::width_for(200.0);
    let panel = ConvertPanel::new(choosing(), width, 150.0, texts());
    for p in panel.parts().iter().filter(|p| p.part != Part::Close) {
        assert!(p.rect.x >= SETTINGS_PAD, "{p:?}");
        assert!(p.rect.right() <= width - SETTINGS_PAD + 0.01, "{p:?}");
    }
    for b in panel.blocks() {
        assert!(b.rect.right() <= width - SETTINGS_PAD + 0.01, "{b:?}");
    }
    // At the usual width they are three to a line, none over another.
    let panel = self::panel(choosing());
    let parts = panel.parts();
    let formats: Vec<_> = parts
        .iter()
        .filter(|p| matches!(p.part, Part::Format(Kind::Audio, _)))
        .collect();
    assert_eq!(formats.len(), 8);
    assert_eq!(formats[0].rect.y, formats[2].rect.y);
    assert!(formats[3].rect.y >= formats[0].rect.bottom());
    for (i, a) in parts.iter().enumerate() {
        for b in &parts[i + 1..] {
            let (a, b) = (a.rect, b.rect);
            let apart = a.right() <= b.x + 0.01
                || b.right() <= a.x + 0.01
                || a.bottom() <= b.y + 0.01
                || b.bottom() <= a.y + 0.01;
            assert!(apart, "{a:?} {b:?}");
        }
    }
}

#[test]
fn sound_only_formats_stand_on_their_own_line() {
    let panel = panel(choosing());
    let heading = panel
        .blocks()
        .into_iter()
        .find(|b| b.text == "Sound only")
        .unwrap();
    let formats = Format::all_for(Kind::Video);
    for (i, format) in formats.iter().enumerate() {
        let p = part(&panel, Part::Format(Kind::Video, i));
        assert_eq!(p.text, format.label());
        let sound = Format::all_for(Kind::Audio).contains(format);
        assert_eq!(p.rect.y >= heading.rect.bottom(), sound, "{format:?}");
    }
    let p = part(&panel, Part::Format(Kind::Video, 5));
    assert_eq!(p.name, "Video (1), Sound only, MP3");
}

/// While no video can be written, a group of videos offers its sound only.
#[test]
fn a_video_group_of_sound_formats_reads_whole() {
    let mut view = choosing();
    let mut videos = group(Kind::Video, 2, Format::Mp3);
    videos.formats = Format::all_for(Kind::Audio).to_vec();
    view.groups = vec![videos];
    let panel = panel(view);
    let read: Vec<String> = panel.blocks().into_iter().map(|b| b.text).collect();
    let at = |text: &str| read.iter().position(|t| t == text).unwrap();
    assert!(at("Video (2)") < at("Sound only"));
    assert!(at("Sound only") < at("Quality"));
    let first = part(&panel, Part::Format(Kind::Video, 0));
    assert_eq!(first.text, "MP3");
    assert_eq!(first.selected, Some(true));
    assert_eq!(first.name, "Video (2), Sound only, MP3");
}

#[test]
fn tab_reaches_every_part() {
    let with_failures = done(summary());
    for view in [choosing(), running(3), with_failures] {
        let mut panel = panel(view);
        let mut wanted: Vec<Part> = panel
            .parts()
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.part)
            .collect();
        let start = wanted.iter().position(|p| *p == panel.focus).unwrap();
        wanted.rotate_left(start);
        let mut seen = Vec::new();
        for _ in 0..wanted.len() {
            seen.push(panel.focus);
            // What has the focus is in view.
            let r = part(&panel, panel.focus).rect;
            assert!(
                panel.focus == Part::Close
                    || r.y >= SETTINGS_HEADER_H - 0.01 && r.bottom() <= HEIGHT,
                "{:?} {r:?}",
                panel.focus
            );
            tab(&mut panel);
        }
        assert_eq!(seen, wanted);
        assert_eq!(panel.focus, wanted[0], "round the end");
        assert!(panel.focus_visible);
    }
}

#[test]
fn a_disabled_convert_is_not_a_stop() {
    let view = View {
        ready: false,
        can_start: false,
        ..choosing()
    };
    let mut panel = panel(view);
    assert!(!part(&panel, Part::Convert).enabled);
    assert_eq!(says(&panel, "Getting ready…"), 3);
    assert!(
        !ids(&panel)
            .iter()
            .any(|p| matches!(p, Part::Format(..) | Part::Quality(..)))
    );
    for _ in 0..20 {
        tab(&mut panel);
        assert_ne!(panel.focus, Part::Convert);
    }
    assert_eq!(panel.click(Part::Convert), Outcome::None);
    let r = part(&panel, Part::Convert).rect;
    assert_eq!(panel.hit(r.x + 1.0, r.y + 1.0), None);
}

#[test]
fn an_empty_list_says_so() {
    let view = View {
        groups: Vec::new(),
        warnings: Vec::new(),
        can_start: false,
        ..choosing()
    };
    let panel = panel(view);
    assert_eq!(says(&panel, "Add files or drop them here"), 1);
    assert_eq!(panel.focus, Part::AddFiles);
    assert_eq!(panel.title(), "Convert files");
}

#[test]
fn arrows_move_between_formats() {
    let mut panel = panel(choosing());
    panel.click(Part::Format(Kind::Audio, 0));
    assert!(!panel.focus_visible);
    assert_eq!(
        panel.key(PanelKey::Right),
        Outcome::Choose(Kind::Audio, Format::M4a)
    );
    assert_eq!(panel.focus, Part::Format(Kind::Audio, 1));
    assert!(panel.focus_visible);
    assert_eq!(
        panel.key(PanelKey::Left),
        Outcome::Choose(Kind::Audio, Format::Mp3)
    );
    assert_eq!(panel.key(PanelKey::Left), Outcome::None, "no wrap");
    assert_eq!(panel.focus, Part::Format(Kind::Audio, 0));
    panel.click(Part::Quality(Kind::Audio, 0));
    assert_eq!(
        panel.key(PanelKey::Right),
        Outcome::Quality(Kind::Audio, Quality::Medium)
    );
    panel.key(PanelKey::Right);
    assert_eq!(panel.key(PanelKey::Right), Outcome::None);
    // Up and down walk the parts.
    panel.key(PanelKey::Up);
    assert_eq!(panel.focus, Part::Quality(Kind::Audio, 1));
    panel.key(PanelKey::Down);
    assert_eq!(panel.focus, Part::Quality(Kind::Audio, 2));
    assert_eq!(
        panel.key(PanelKey::Activate),
        Outcome::Quality(Kind::Audio, Quality::Small)
    );
    assert!(panel.focus_visible);
}

#[test]
fn clicks_give_their_outcomes() {
    let mut panel = panel(choosing());
    for (part, outcome) in [
        (Part::Close, Outcome::Close),
        (Part::AddFiles, Outcome::AddFiles),
        (Part::AddFolder, Outcome::AddFolder),
        (
            Part::Format(Kind::Picture, 2),
            Outcome::Choose(Kind::Picture, Format::WebP),
        ),
        (
            Part::Quality(Kind::Video, 2),
            Outcome::Quality(Kind::Video, Quality::Small),
        ),
        (Part::Beside, Outcome::Beside),
        (Part::ChooseFolder, Outcome::ChooseFolder),
        (Part::Convert, Outcome::Convert),
        (Part::Cancel, Outcome::None),
    ] {
        assert_eq!(panel.click(part), outcome, "{part:?}");
    }
    let format = self::part(&panel, Part::Format(Kind::Audio, 0));
    assert_eq!(format.selected, Some(true));
    assert_eq!(format.name, "Audio (45), MP3");
    let quality = self::part(&panel, Part::Quality(Kind::Audio, 1));
    assert_eq!(quality.selected, Some(false));
    assert_eq!(quality.name, "Audio (45), Quality, Medium");
    let (x, y) = format.rect.center();
    panel.scroll_by(-10_000.0);
    assert_eq!(panel.hit(x, y), Some(Part::Format(Kind::Audio, 0)));
    assert_eq!(panel.hit(1.0, y), None);
}

#[test]
fn lossless_hides_the_quality() {
    let mut view = choosing();
    view.groups = vec![group(Kind::Audio, 1, Format::Flac)];
    let lossless = panel(view.clone());
    assert!(
        !ids(&lossless)
            .iter()
            .any(|p| matches!(p, Part::Quality(..)))
    );
    assert_eq!(says(&lossless, "Quality"), 0);
    view.groups = vec![group(Kind::Audio, 1, Format::Opus)];
    assert!(ids(&panel(view)).contains(&Part::Quality(Kind::Audio, 2)));
}

#[test]
fn the_chosen_folder_is_shown_and_asked_for() {
    let mut view = choosing();
    view.destination = Destination::Folder(PathBuf::from("out/a very long folder name"));
    let panel = panel(view.clone());
    assert_eq!(part(&panel, Part::Beside).selected, Some(false));
    let folder = part(&panel, Part::ChooseFolder);
    assert_eq!(folder.selected, Some(true));
    assert!(folder.name.ends_with("a very long folder name"));
    assert_eq!(says(&panel, "out/a very long folder name"), 1);
    assert!(!folder.primary);

    let cannot = "Lanterna cannot write in this folder. Choose another one.";
    let mut panel = self::panel(choosing());
    panel.set_size(SETTINGS_W, 200.0);
    view.needs_folder = true;
    assert_eq!(panel.update(view.clone()), [cannot]);
    assert_eq!(panel.cannot_write(), Some(cannot));
    // While it stays, it is not said again.
    view.scanning = !view.scanning;
    assert_eq!(panel.update(view), Vec::<String>::new());
    assert_eq!(panel.focus, Part::ChooseFolder);
    let folder = part(&panel, Part::ChooseFolder);
    assert!(folder.primary);
    assert!(folder.rect.y >= SETTINGS_HEADER_H && folder.rect.bottom() <= 200.0);
    assert_eq!(says(&panel, cannot), 1);
}

#[test]
fn running_shows_only_progress_and_cancel() {
    let mut panel = panel(choosing());
    panel.click(Part::Convert);
    panel.scroll_by(100.0);
    panel.update(running(21));
    assert_eq!(ids(&panel), [Part::Close, Part::Cancel]);
    assert_eq!(part(&panel, Part::Cancel).text, "Cancel");
    assert_eq!(shown(&panel)[..2], ["21 of 48", "21 of 48"]);
    assert_eq!(says(&panel, "Evening song.flac"), 1);
    let bar = panel
        .blocks()
        .into_iter()
        .find_map(|b| match b.kind {
            BlockKind::Progress(share) => Some(share),
            _ => None,
        })
        .unwrap();
    assert_eq!(bar, 21.0 / 48.0);
    // Enter pressed twice on Convert must not stop the batch.
    assert_eq!(panel.focus, Part::Close);
    assert_eq!(panel.click(Part::Cancel), Outcome::Cancel);
}

#[test]
fn done_lists_the_failures() {
    let mut panel = panel(done(summary()));
    assert_eq!(panel.focus, Part::ShowFolder);
    assert_eq!(
        ids(&panel),
        [
            Part::Close,
            Part::ShowFolder,
            Part::Again,
            Part::Failure(0),
            Part::Failure(1)
        ]
    );
    assert_eq!(says(&panel, "Files converted: 2"), 1);
    assert_eq!(says(&panel, "Not converted: 2"), 1);
    assert_eq!(panel.failures_name(), "Not converted: 2");
    let first = part(&panel, Part::Failure(0));
    assert_eq!(first.text, "broken.mp3");
    assert_eq!(first.detail, "The file is no longer there");
    assert_eq!(first.name, "broken.mp3, The file is no longer there");
    assert_eq!(
        part(&panel, Part::Failure(1)).detail,
        "The file has no sound"
    );
    assert_eq!(panel.click(Part::Failure(0)), Outcome::None);
    assert_eq!(
        panel.click(Part::ShowFolder),
        Outcome::ShowFolder(PathBuf::from("music/one.wav"))
    );
    assert_eq!(panel.click(Part::Again), Outcome::Again);
}

#[test]
fn done_counts_what_was_not_made() {
    let panel = panel(done(Summary {
        skipped: 4,
        not_smaller: 5,
        left: 6,
        cancelled: true,
        ..Summary::default()
    }));
    for text in [
        "Files converted: 0",
        "Already in this format: 4",
        "Not smaller than the original: 5",
        "Not started: 6",
    ] {
        assert_eq!(says(&panel, text), 1, "{text}");
    }
    assert_eq!(says(&panel, "Not converted: 0"), 0);
    // Nothing was made: there is nothing to show.
    assert_eq!(ids(&panel), [Part::Close, Part::Again]);
    // After a cancel Enter must not clear what is said here.
    assert_eq!(panel.focus, Part::Close);
}

#[test]
fn a_full_disk_is_said_once() {
    let full = |name: &str| (PathBuf::from(name), Failure::DiskFull);
    let panel = panel(done(Summary {
        failed: vec![full("a.mp3"), full("b.mp3")],
        left: 7,
        ..Summary::default()
    }));
    assert_eq!(says(&panel, "The disk is full"), 1);
    assert_eq!(part(&panel, Part::Failure(1)).text, "b.mp3");
    assert_eq!(part(&panel, Part::Failure(1)).detail, "");
    assert_eq!(
        part(&panel, Part::Failure(1)).name,
        "b.mp3, The disk is full"
    );
}

#[test]
fn a_long_list_of_failures_is_cut() {
    let failed = |n: usize| {
        (0..n)
            .map(|i| (PathBuf::from(format!("{i}.mp3")), Failure::Stalled))
            .collect()
    };
    let summary = |n| Summary {
        failed: failed(n),
        ..Summary::default()
    };
    let panel = panel(done(summary(100)));
    assert!(!shown(&panel).iter().any(|t| t.starts_with("and ")));
    let panel = self::panel(done(summary(10_000)));
    let listed = ids(&panel)
        .iter()
        .filter(|p| matches!(p, Part::Failure(_)))
        .count();
    assert_eq!(listed, 100);
    assert_eq!(says(&panel, "and 9900 more"), 1);
    // The keyboard at the last file shows what follows it.
    let mut panel = panel;
    panel.focus = Part::Failure(98);
    tab(&mut panel);
    assert_eq!(panel.focus, Part::Failure(99));
    assert_eq!(panel.scroll, panel.max_scroll());
    assert_eq!(says(&panel, "Not converted: 10000"), 1);
}

#[test]
fn done_can_ask_for_a_folder() {
    let mut view = done(Summary {
        failed: vec![(PathBuf::from("a.mp3"), Failure::CannotWrite)],
        ..Summary::default()
    });
    view.needs_folder = true;
    let mut panel = panel(view);
    assert_eq!(panel.focus, Part::ChooseFolder);
    assert!(part(&panel, Part::ChooseFolder).primary);
    assert_eq!(panel.click(Part::ChooseFolder), Outcome::ChooseFolder);
    let cannot = "Lanterna cannot write in this folder. Choose another one.";
    assert_eq!(says(&panel, cannot), 1);
}

#[test]
fn updating_keeps_focus_and_scroll() {
    let measured = Rc::new(Cell::new(0));
    let counted = Rc::clone(&measured);
    let mut texts = texts();
    texts.note_height = Rc::new(move |text, width| {
        counted.set(counted.get() + 1);
        note_height(text, width)
    });
    let mut panel = ConvertPanel::new(choosing(), SETTINGS_W, 300.0, texts);
    panel.click(Part::Format(Kind::Picture, 1));
    panel.scroll_by(120.0);
    panel.hot = Some(Part::Format(Kind::Picture, 1));
    let (scroll, before) = (panel.scroll, measured.get());
    assert!(scroll > 0.0);

    panel.update(choosing());
    let mut view = choosing();
    view.groups[1].choice.format = Format::Png;
    panel.update(view);
    assert_eq!(panel.focus, Part::Format(Kind::Picture, 1));
    assert_eq!(panel.hot, Some(Part::Format(Kind::Picture, 1)));
    assert_eq!(panel.scroll, scroll);
    assert_eq!(measured.get(), before, "no text is measured again");

    // A part that goes leaves the focus to its neighbour.
    panel.click(Part::Quality(Kind::Audio, 2));
    let mut view = choosing();
    view.groups[0].choice.format = Format::Wav;
    panel.update(view);
    assert_eq!(panel.focus, Part::Format(Kind::Picture, 2));

    // While running only the numbers and the name change.
    panel.update(running(1));
    panel.key(PanelKey::Tab { backwards: false });
    panel.update(running(2));
    assert_eq!(panel.focus, Part::Cancel);
    assert_eq!(says(&panel, "2 of 48"), 2);
    assert_eq!(measured.get(), before);
}

/// The width the stand-in text engine gives a text on one line.
fn natural(text: &str) -> f32 {
    text.chars().count() as f32 * 7.0
}

fn qualities(panel: &ConvertPanel) -> Vec<PartView> {
    panel
        .parts()
        .into_iter()
        .filter(|p| matches!(p.part, Part::Quality(Kind::Audio, _)))
        .collect()
}

#[test]
fn quality_buttons_are_as_wide_as_their_words_need() {
    let mut view = choosing();
    view.groups.truncate(1);
    let english = qualities(&panel(view.clone()));
    assert!(english.iter().all(|p| p.rect.w == english[0].rect.w));

    let texts = texts();
    set_language("es");
    let spanish = ConvertPanel::new(view.clone(), SETTINGS_W, HEIGHT, texts);
    let parts = qualities(&spanish);
    for p in &parts {
        assert!(p.rect.w >= natural(&p.text) + 16.0, "{p:?}");
        assert_eq!(p.rect.y, parts[0].rect.y);
    }
    assert!(parts[2].rect.w > parts[0].rect.w);
    assert!((parts[2].rect.right() - (SETTINGS_W - SETTINGS_PAD)).abs() < 0.01);

    let mut narrow = spanish;
    narrow.set_size(PlaylistPanel::width_for(200.0), HEIGHT);
    let parts = qualities(&narrow);
    assert!(parts.iter().all(|p| p.rect.w == parts[0].rect.w));
    assert!(parts[1].rect.y >= parts[0].rect.bottom());
    assert!(parts[2].rect.y >= parts[1].rect.bottom());
    // So do the two buttons that add files.
    let add = part(&narrow, Part::AddFiles).rect;
    assert!(part(&narrow, Part::AddFolder).rect.y >= add.bottom());
}

#[test]
fn qualities_side_by_side_are_one_control() {
    let mut view = choosing();
    view.groups.truncate(1);
    let mut panel = panel(view);
    let parts = qualities(&panel);
    let (first, last) = (parts[0].rect, parts[2].rect);
    assert!(parts.iter().all(|p| p.joined));
    assert!(!part(&panel, Part::Convert).joined);
    assert_eq!(
        panel.frames(),
        [Rect::new(first.x, first.y, last.right() - first.x, first.h)]
    );
    // It scrolls with them.
    panel.set_size(SETTINGS_W, 120.0);
    panel.scroll = 10.0;
    assert_eq!(panel.frames()[0].y, qualities(&panel)[0].rect.y);
    panel.set_size(PlaylistPanel::width_for(200.0), HEIGHT);
    set_language("es");
    panel.set_size(PlaylistPanel::width_for(200.0), HEIGHT);
    assert!(qualities(&panel).iter().all(|p| !p.joined));
    assert_eq!(panel.frames(), []);
}

#[test]
fn a_folder_being_listed_is_said() {
    let mut view = choosing();
    view.scanning = true;
    view.can_start = false;
    let panel = panel(view.clone());
    assert_eq!(says(&panel, "Getting ready…"), 1);
    let note = panel
        .blocks()
        .into_iter()
        .find(|b| b.text == "Getting ready…")
        .unwrap();
    assert!(note.rect.bottom() <= part(&panel, Part::Convert).rect.y);
    view.groups.clear();
    let empty = self::panel(view);
    assert_eq!(says(&empty, "Getting ready…"), 1);
    assert_eq!(says(&empty, "Add files or drop them here"), 0);
}

#[test]
fn a_new_language_lays_out_again_at_the_same_size() {
    let mut panel = panel(choosing());
    set_language("it");
    panel.set_size(SETTINGS_W, HEIGHT);
    assert_eq!(part(&panel, Part::Convert).text, t("convert_start"));
}

#[test]
fn a_new_phase_brings_the_focus_into_view_and_drops_the_pointer() {
    let mut panel = panel(running(3));
    panel.hot = Some(Part::Cancel);
    panel.pressed = Some(Part::Cancel);
    panel.scroll = 10.0;
    panel.update(done(summary()));
    assert_eq!(panel.focus, Part::ShowFolder);
    assert_eq!(panel.scroll, 0.0);
    assert_eq!((panel.hot, panel.pressed), (None, None));

    let mut short = ConvertPanel::new(running(3), SETTINGS_W, 130.0, texts());
    short.update(done(summary()));
    let r = part(&short, short.focus).rect;
    assert!(
        r.y >= SETTINGS_HEADER_H && r.bottom() <= 130.0 - 8.0,
        "{r:?}"
    );
    let new = ConvertPanel::new(done(summary()), SETTINGS_W, 130.0, texts());
    let r = part(&new, new.focus).rect;
    assert!(r.bottom() <= 130.0 - 8.0, "{r:?}");
}

#[test]
fn what_is_scrolled_out_of_sight_takes_no_click() {
    let mut panel = ConvertPanel::new(choosing(), SETTINGS_W, 300.0, texts());
    panel.scroll_by(120.0);
    let (mut above, mut inside, mut below) = (0, 0, 0);
    for p in panel.parts() {
        let (x, y) = p.rect.center();
        if p.part == Part::Close {
            assert_eq!(panel.hit(x, y), Some(Part::Close));
        } else if y < SETTINGS_HEADER_H {
            above += 1;
            assert_ne!(panel.hit(x, y), Some(p.part), "{p:?}");
        } else if y >= 300.0 - 8.0 {
            below += 1;
            assert_eq!(panel.hit(x, y), None, "{p:?}");
        } else {
            inside += 1;
            assert_eq!(panel.hit(x, y), Some(p.part), "{p:?}");
        }
    }
    assert!(above > 0 && inside > 0 && below > 0);
}

#[test]
fn a_convert_greyed_for_a_while_keeps_the_focus() {
    let mut listing = choosing();
    listing.scanning = true;
    listing.can_start = false;
    let mut panel = panel(choosing());
    panel.click(Part::Convert);
    panel.update(listing.clone());
    assert_eq!(panel.focus, Part::Convert);
    assert_eq!(panel.key(PanelKey::Activate), Outcome::None);
    panel.update(choosing());
    assert_eq!(panel.focus, Part::Convert);

    // Tab goes on from where it is, and then it stays where the user put it.
    panel.update(listing.clone());
    panel.key(PanelKey::Tab { backwards: true });
    assert_eq!(panel.focus, Part::ChooseFolder);
    panel.update(choosing());
    assert_eq!(panel.focus, Part::ChooseFolder);
    panel.click(Part::Convert);
    panel.update(listing);
    tab(&mut panel);
    assert_eq!(panel.focus, Part::Close);
}

#[test]
fn enter_twice_on_cancel_keeps_the_summary() {
    let cancelled = |made: Vec<PathBuf>| {
        done(Summary {
            made,
            left: 3,
            cancelled: true,
            ..Summary::default()
        })
    };
    let mut panel = panel(running(1));
    panel.click(Part::Cancel);
    panel.update(cancelled(Vec::new()));
    assert_eq!(panel.focus, Part::Close);
    let mut panel = self::panel(running(1));
    panel.update(cancelled(vec![PathBuf::from("a.wav")]));
    assert_eq!(panel.focus, Part::ShowFolder);
}

#[test]
fn a_group_with_nothing_to_write_says_so() {
    let mut view = choosing();
    view.groups = vec![group(Kind::Picture, 2, Format::Jpg)];
    view.groups[0].formats.clear();
    let panel = panel(view);
    let blocks = panel.blocks();
    let heading = blocks
        .iter()
        .position(|b| b.text == "Pictures (2)")
        .unwrap();
    assert_eq!(
        blocks[heading + 1].text,
        "Lanterna cannot convert these files on this computer."
    );
    assert_eq!(blocks[heading + 1].kind, BlockKind::Note);
    assert!(
        !ids(&panel)
            .iter()
            .any(|p| matches!(p, Part::Format(..) | Part::Quality(..)))
    );
}

#[test]
fn each_loss_is_said_in_words_of_its_own() {
    let mut view = choosing();
    view.warnings = [
        Loss::Cover,
        Loss::Chapters,
        Loss::Channels,
        Loss::Tags,
        Loss::Damaged,
    ]
    .map(|loss| Warning { loss, files: 2 })
    .to_vec();
    let panel = panel(view);
    for text in [
        "Without the cover: 2",
        "Without the chapters: 2",
        "With fewer sound channels: 2",
        "Without some information: 2",
        "Damaged, converted as far as possible: 2",
    ] {
        assert_eq!(says(&panel, text), 1, "{text}");
    }
}

/// A song without some tags and a picture without some information are told with the same words.
#[test]
fn two_losses_of_the_same_words_are_one_line() {
    let of = |loss, files| Warning { loss, files };
    let mut view = choosing();
    view.warnings = vec![of(Loss::Tags, 2), of(Loss::Cover, 1), of(Loss::Metadata, 3)];
    let before = panel(view);
    let lost = [Loss::Metadata, Loss::Tags, Loss::Cover, Loss::Tags];
    let after = panel(done(Summary {
        lost: lost.map(|loss| (PathBuf::from("a"), loss)).to_vec(),
        ..summary()
    }));
    for (panel, files) in [(before, 5), (after, 3)] {
        let line = format!("Without some information: {files}");
        assert_eq!(says(&panel, &line), 1, "{line}");
        assert_eq!(says(&panel, "Without the cover: 1"), 1);
        let blocks = panel.blocks();
        let lines = blocks
            .iter()
            .filter(|b| b.text.starts_with("Without some information"));
        assert_eq!(lines.count(), 1);
    }
}

/// The loss after `loss`, from the first one to the last. A new one does not compile until it has
/// its place here, and so is asked for its words below.
fn loss_after(loss: Option<Loss>) -> Option<Loss> {
    use Loss::*;
    let Some(loss) = loss else { return Some(Cover) };
    match loss {
        Cover => Some(Chapters),
        Chapters => Some(Transparency),
        Transparency => Some(Hdr),
        Hdr => Some(Clip),
        Clip => Some(Animation),
        Animation => Some(Metadata),
        Metadata => Some(Depth),
        Depth => Some(Colours),
        Colours => Some(Channels),
        Channels => Some(Tags),
        Tags => Some(OtherVideos),
        OtherVideos => Some(DolbyVision),
        DolbyVision => Some(SubtitleStyle),
        SubtitleStyle => Some(PictureSubtitles),
        PictureSubtitles => Some(Subtitles),
        Subtitles => Some(Spherical),
        Spherical => Some(Forced),
        Forced => Some(Data),
        Data => Some(SoundTracks),
        SoundTracks => Some(Alpha),
        Alpha => Some(Damaged),
        Damaged => Some(Size),
        Size => None,
    }
}

/// The same for the reasons a file is never converted.
fn refusal_after(refusal: Option<&Refusal>) -> Option<Refusal> {
    use Refusal::*;
    let Some(refusal) = refusal else {
        return Some(NotMedia);
    };
    match refusal {
        NotMedia => Some(NoSound),
        NoSound => Some(NoVideo),
        NoVideo => Some(Protected),
        Protected => Some(Network),
        Network => Some(Unreadable(String::new())),
        Unreadable(_) => Some(Unsupported(String::new())),
        Unsupported(_) => Some(TooLarge),
        TooLarge => Some(TooLong),
        TooLong => Some(NotOffered(Format::Jpg)),
        NotOffered(_) => Some(NeedsHardware),
        NeedsHardware => Some(NoMemory),
        NoMemory => Some(Hdr),
        Hdr => Some(DolbyVisionOnly),
        DolbyVisionOnly => Some(Camera360),
        Camera360 => Some(MissingLens),
        MissingLens => Some(TooLongForGif),
        TooLongForGif => Some(Colours),
        Colours => None,
    }
}

fn every_loss() -> impl Iterator<Item = Loss> {
    std::iter::successors(loss_after(None), |&loss| loss_after(Some(loss)))
}

fn every_refusal() -> impl Iterator<Item = Refusal> {
    std::iter::successors(refusal_after(None), |refusal| refusal_after(Some(refusal)))
}

#[test]
fn every_loss_and_refusal_has_words_in_every_language() {
    let mut ids: Vec<_> = every_loss().map(loss_id).collect();
    for refusal in every_refusal() {
        let id = failure_id(&Failure::Refused(refusal.clone()));
        // A format is refused this way only where the build lacks its encoder or muxer, and such a
        // format is not offered, so there is nothing more to say of it.
        let vague = matches!(refusal, Refusal::NotOffered(_));
        assert_eq!(id == "convert_error", vague, "{refusal:?}: {id}");
        ids.push(id);
    }
    for id in ids {
        assert!(text_ids().contains(&id), "{id}");
        for (code, _) in UI_LANGUAGES {
            let words = t_in(code, id);
            assert!(!words.is_empty() && words != id, "{code}: {id}");
        }
    }
}

#[test]
fn every_loss_has_words_of_its_own() {
    set_language("en");
    let mut said = Vec::new();
    for loss in every_loss() {
        let id = loss_id(loss);
        assert!(!said.contains(&id), "{loss:?} says {id}");
        // Of the colours of a GIF its words say how many it has.
        let counted = t(id).contains("{count}");
        assert_eq!(counted, loss != Loss::Colours, "{loss:?}: {}", t(id));
        said.push(id);
    }
}

#[test]
fn the_folder_line_is_told_apart() {
    let view = View {
        destination: Destination::Folder(PathBuf::from("/music/new")),
        ..choosing()
    };
    let panel = panel(view);
    let paths: Vec<_> = panel
        .blocks()
        .into_iter()
        .filter(|b| b.kind == BlockKind::Path)
        .map(|b| b.text)
        .collect();
    assert_eq!(paths, ["/music/new"]);
}

#[test]
fn a_cut_path_keeps_the_name_of_the_folder() {
    let fits = |max: usize| move |text: &str| text.chars().count() <= max;
    let path = r"C:\Users\someone\Music\Old records\Live";
    assert_eq!(cut_path(path, fits(60)), path);
    assert_eq!(cut_path(path, fits(16)), r"C:\Users\s…\Live");
    assert_eq!(cut_path(path, fits(6)), r"…\Live");
    assert_eq!(cut_path("/a/b/a very long name", fits(9)), "a ve…name");
    assert_eq!(cut_path("/a/b/c/last/", fits(9)), "/a…/last/");
    // Characters of more than one byte are not split.
    assert_eq!(cut_path("/èèèèèè/🎵🎵", fits(6)), "/è…/🎵🎵");
    assert_eq!(cut_path("abc", fits(0)), "…");
}

#[test]
fn the_reading_order_goes_down_the_panel() {
    let mut panel = panel(done(summary()));
    panel.set_size(360.0, 200.0);
    let (parts, blocks) = (panel.parts(), panel.blocks());
    let order = panel.reading_order();
    assert_eq!(order.len(), parts.len() + blocks.len());
    assert_eq!(order[0], Item::Part(0));
    let tops: Vec<f32> = order[1..]
        .iter()
        .map(|item| match *item {
            Item::Part(i) => parts[i].rect.y,
            Item::Block(i) => blocks[i].rect.y,
        })
        .collect();
    assert!(tops.windows(2).all(|pair| pair[0] <= pair[1]), "{tops:?}");
}

#[test]
fn a_part_takes_the_focus_on_request() {
    let view = View {
        ready: false,
        can_start: false,
        ..choosing()
    };
    let mut panel = panel(view);
    assert!(panel.focus_part(Part::AddFolder));
    assert_eq!(panel.focus, Part::AddFolder);
    assert!(panel.focus_visible);
    assert!(!panel.focus_part(Part::Convert), "greyed");
    assert!(!panel.focus_part(Part::Cancel), "not there");
    assert_eq!(panel.focus, Part::AddFolder);
}

#[test]
fn the_end_of_a_batch_has_a_notice() {
    set_language("en");
    let notice = |made, failed| finished_notice(Notice::Finished { made, failed }, &t);
    assert_eq!(notice(3, 0), ("Files converted: 3".to_string(), false));
    let both = "Files converted: 1 · Not converted: 2".to_string();
    assert_eq!(notice(1, 2), (both, true));
}

fn block_ids(panel: &ConvertPanel) -> Vec<(BlockId, String)> {
    panel.blocks().into_iter().map(|b| (b.id, b.text)).collect()
}

#[test]
fn a_text_keeps_its_id_when_others_come_and_go() {
    set_language("en");
    let mut preparing = choosing();
    preparing.scanning = true;
    let before = block_ids(&panel(choosing()));
    let after = block_ids(&panel(preparing));
    assert_eq!(after.len(), before.len() + 1);
    for text in &before {
        assert!(after.contains(text), "{text:?}");
    }
    let views = [
        choosing(),
        running(3),
        done(summary()),
        View {
            needs_folder: true,
            destination: Destination::Folder(PathBuf::from("out")),
            ..choosing()
        },
    ];
    for view in views {
        let ids = block_ids(&panel(view));
        for (i, (id, _)) in ids.iter().enumerate() {
            assert!(ids[i + 1..].iter().all(|(other, _)| other != id), "{id:?}");
        }
    }
}

#[test]
fn space_and_enter_are_left_alone_until_the_focus_shows() {
    let mut panel = panel(choosing());
    assert!(!panel.takes(PanelKey::Activate));
    assert!(panel.takes(PanelKey::Tab { backwards: false }));
    assert!(panel.takes(PanelKey::Down));
    tab(&mut panel);
    assert!(panel.takes(PanelKey::Activate));
    panel.click(Part::AddFiles);
    assert!(!panel.takes(PanelKey::Activate));
}

#[test]
fn a_greyed_part_is_found_under_the_pointer() {
    let mut view = choosing();
    view.can_start = false;
    view.groups.truncate(1);
    let panel = panel(view);
    let rect = part(&panel, Part::Convert).rect;
    let (x, y) = (rect.x + 1.0, rect.y + 1.0);
    // Only where it is shown: the panel is tall enough for it here.
    assert!(rect.bottom() < panel.height);
    assert_eq!(panel.hit(x, y), None);
    assert_eq!(panel.under(x, y), Some(Part::Convert));
}

#[test]
fn the_focus_ring_of_every_part_is_inside_what_is_drawn() {
    // How far the ring is drawn around a part.
    const RING: f32 = 5.0;
    for (view, height) in [
        (choosing(), HEIGHT),
        (choosing(), 260.0),
        (done(summary()), 200.0),
    ] {
        let mut panel = ConvertPanel::new(view, SETTINGS_W, height, texts());
        let parts = panel.parts().len();
        for key in [PanelKey::Tab { backwards: false }, PanelKey::Up] {
            for _ in 0..parts {
                panel.key(key);
                if panel.focus == Part::Close {
                    continue;
                }
                let r = part(&panel, panel.focus).rect;
                assert!(
                    r.y - RING >= SETTINGS_HEADER_H && r.bottom() + RING <= height - 8.0,
                    "{:?} {r:?}",
                    panel.focus
                );
            }
        }
    }
}

#[test]
fn a_destination_refused_has_a_notice() {
    set_language("en");
    let said = "Lanterna cannot write in this folder. Choose another one.";
    assert_eq!(
        finished_notice(Notice::CannotWrite, &t),
        (said.to_string(), true)
    );
}

#[test]
fn a_gif_of_a_picture_has_no_quality_to_choose() {
    let mut view = choosing();
    view.groups = vec![group(Kind::Picture, 1, Format::Gif)];
    let gif = panel(view.clone());
    assert!(!ids(&gif).iter().any(|p| matches!(p, Part::Quality(..))));
    view.groups = vec![group(Kind::Picture, 1, Format::Avif)];
    assert!(ids(&panel(view)).contains(&Part::Quality(Kind::Picture, 2)));
}

#[test]
fn the_session_is_taken_in_at_most_once_a_frame() {
    let t0 = Instant::now();
    assert_eq!(frame_wait(None, t0), None);
    assert_eq!(
        frame_wait(Some(t0), t0 + Duration::from_millis(6)),
        Some(Duration::from_millis(10))
    );
    assert_eq!(frame_wait(Some(t0), t0 + FRAME), None);
}

#[test]
fn done_says_what_the_new_files_are_without() {
    let of = |name: &str, loss| (PathBuf::from(name), loss);
    let panel = panel(done(Summary {
        lost: vec![
            of("a.m4a", Loss::Chapters),
            of("b.m4a", Loss::Cover),
            of("b.m4a", Loss::Chapters),
        ],
        skipped: 1,
        ..summary()
    }));
    let blocks = panel.blocks();
    let at = |id| blocks.iter().position(|b| b.id == id).unwrap();
    let chapters = &blocks[at(BlockId::Lost(Loss::Chapters))];
    assert_eq!(chapters.text, "Without the chapters: 2");
    assert_eq!(chapters.kind, BlockKind::Warning);
    assert_eq!(
        blocks[at(BlockId::Lost(Loss::Cover))].text,
        "Without the cover: 1"
    );
    // After the counts, in the order they are met, and before the buttons.
    assert!(at(BlockId::Skipped) < at(BlockId::Lost(Loss::Chapters)));
    assert!(at(BlockId::Lost(Loss::Chapters)) < at(BlockId::Lost(Loss::Cover)));
    let cover = &blocks[at(BlockId::Lost(Loss::Cover))];
    assert!(cover.rect.bottom() <= part(&panel, Part::ShowFolder).rect.y);
}

#[test]
fn a_group_that_waits_for_the_card_says_so() {
    let mut view = choosing();
    view.groups = vec![Group {
        formats: Vec::new(),
        waiting: true,
        ..group(Kind::Video, 1, Format::Mp4)
    }];
    view.can_start = false;
    let panel = panel(view);
    assert_eq!(says(&panel, "Getting ready…"), 1);
    assert!(!ids(&panel).iter().any(|p| matches!(p, Part::Format(..))));
}

#[test]
fn the_videos_copied_are_said_in_their_group() {
    let copied = |count| {
        let mut view = choosing();
        view.groups[2].copied = count;
        panel(view)
    };
    let panel = copied(3);
    let blocks = panel.blocks();
    let note = blocks.iter().find(|b| b.id == BlockId::Copied).unwrap();
    assert_eq!(note.text, "Without loss: 3");
    let at = |id| blocks.iter().find(|b| b.id == id).unwrap().rect.y;
    assert!(at(BlockId::Copied) > at(BlockId::Quality(Kind::Video)));
    assert!(at(BlockId::Copied) < at(BlockId::SaveIn));
    assert!(!copied(0).blocks().iter().any(|b| b.id == BlockId::Copied));
}

#[test]
fn the_end_says_what_was_encoded_without_the_card() {
    let ended = |without_card| {
        shown(&panel(done(Summary {
            without_card,
            ..summary()
        })))
    };
    let text = "Encoded without the graphics card: 2".to_string();
    assert!(ended(2).contains(&text));
    assert!(!ended(0).iter().any(|t| t.starts_with("Encoded without")));
}

#[test]
fn a_file_too_long_for_its_format_says_so() {
    let mut summary = summary();
    summary.failed = vec![(
        PathBuf::from("music/concert.flac"),
        Failure::Refused(Refusal::TooLong),
    )];
    let panel = panel(done(summary));
    let why = "The file is too long for this format";
    assert_eq!(part(&panel, Part::Failure(0)).detail, why);
}

#[cfg(unix)]
#[test]
fn a_folder_lent_by_the_portal_is_shown_by_its_name() {
    for (path, shown) in [
        ("/run/user/1000/doc/ab12cd34/Music", "Music"),
        ("/run/flatpak/doc/ab12cd34/Music/New", "Music/New"),
        ("/run/user/1000/doc/ab12cd34", "/run/user/1000/doc/ab12cd34"),
        ("/run/user/1000/gvfs/share", "/run/user/1000/gvfs/share"),
        ("/home/anna/Music", "/home/anna/Music"),
    ] {
        assert_eq!(sections::shown_folder(Path::new(path)), shown);
    }
}

#[test]
fn a_file_that_keeps_its_size_is_said_in_words() {
    let mut view = choosing();
    view.warnings = vec![Warning {
        loss: Loss::Size,
        files: 2,
    }];
    assert_eq!(says(&panel(view), "Kept at their own size: 2"), 1);
}

/// A panel of one group of this kind, format and size.
fn sized(kind: Kind, format: Format, size: Size) -> View {
    let mut group = group(kind, 1, format);
    group.choice.size = size;
    View {
        groups: vec![group],
        warnings: Vec::new(),
        ..choosing()
    }
}

fn pictures(size: Size) -> View {
    sized(Kind::Picture, Format::Png, size)
}

fn size_buttons(panel: &ConvertPanel) -> Vec<PartView> {
    panel
        .parts()
        .into_iter()
        .filter(|p| matches!(p.part, Part::Size(..)))
        .collect()
}

fn size_steps(panel: &ConvertPanel) -> Vec<PartView> {
    panel
        .parts()
        .into_iter()
        .filter(|p| matches!(p.part, Part::SizeStep(..)))
        .collect()
}

fn longest_line(panel: &ConvertPanel) -> Option<Block> {
    panel
        .blocks()
        .into_iter()
        .find(|b| matches!(b.id, BlockId::SizeLongest(_)))
}

#[test]
fn pictures_and_videos_have_a_row_of_sizes() {
    for (kind, format) in [
        (Kind::Picture, Format::Png),
        (Kind::Picture, Format::Jpg),
        (Kind::Video, Format::Mp4),
        (Kind::Video, Format::Gif),
    ] {
        let panel = panel(sized(kind, format, Size::Original));
        let texts: Vec<_> = size_buttons(&panel).into_iter().map(|p| p.text).collect();
        assert_eq!(texts, ["Original", "4K", "1080p", "720p", "Custom"]);
        assert_eq!(says(&panel, "Size"), 1);
        assert_eq!(longest_line(&panel), None);
        assert_eq!(size_steps(&panel), []);
    }
    for (kind, format) in [(Kind::Audio, Format::Mp3), (Kind::Video, Format::Mp3)] {
        let panel = panel(sized(kind, format, Size::Hd));
        assert_eq!(size_buttons(&panel), [], "{kind:?} {format:?}");
        assert_eq!(says(&panel, "Size"), 0);
        assert_eq!(longest_line(&panel), None);
    }
}

#[test]
fn the_size_chosen_says_its_longest_side() {
    for (size, chosen, line) in [
        (Size::Original, 0, None),
        (Size::Uhd, 1, Some("Longest side: 3840 px")),
        (Size::FullHd, 2, Some("Longest side: 1920 px")),
        (Size::Hd, 3, Some("Longest side: 1280 px")),
        // The same pixels as 1080p, but asked for as Custom.
        (Size::Custom(1920), 4, Some("Longest side: 1920 px")),
    ] {
        let panel = panel(pictures(size));
        for (i, p) in size_buttons(&panel).iter().enumerate() {
            assert_eq!(p.selected, Some(i == chosen), "{size:?} {p:?}");
        }
        assert_eq!(longest_line(&panel).map(|b| b.text).as_deref(), line);
        let custom = matches!(size, Size::Custom(_));
        assert_eq!(size_steps(&panel).len(), if custom { 2 } else { 0 });
    }
}

#[test]
fn the_steps_of_custom_stand_beside_its_line_and_stop_at_its_ends() {
    for (longest, smaller, larger) in [(320, false, true), (1600, true, true), (7680, true, false)]
    {
        let panel = panel(pictures(Size::Custom(longest)));
        let steps = size_steps(&panel);
        assert_eq!(steps[0].part, Part::SizeStep(Kind::Picture, false));
        assert_eq!(steps[1].part, Part::SizeStep(Kind::Picture, true));
        assert_eq!([&steps[0].text, &steps[1].text], ["−", "+"]);
        assert_eq!([steps[0].enabled, steps[1].enabled], [smaller, larger]);
        assert_eq!(steps[0].selected, None);
        let line = longest_line(&panel).unwrap();
        assert_eq!(line.rect.y, steps[0].rect.y);
        assert!(steps[0].rect.right() <= line.rect.x);
        assert!(line.rect.right() <= steps[1].rect.x);
    }
}

#[test]
fn a_size_clicked_gives_its_outcome() {
    let kind = Kind::Picture;
    let mut panel = panel(pictures(Size::Original));
    for (i, size) in [
        Size::Original,
        Size::Uhd,
        Size::FullHd,
        Size::Hd,
        Size::Custom(1600),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(panel.click(Part::Size(kind, i)), Outcome::Size(kind, size));
    }
    // Custom starts from the size of now, and pressed again changes nothing.
    for (now, custom) in [(Size::Uhd, 3840), (Size::Custom(800), 800)] {
        panel.update(pictures(now));
        let outcome = panel.click(Part::Size(kind, 4));
        assert_eq!(outcome, Outcome::Size(kind, Size::Custom(custom)));
    }
    let smaller = panel.click(Part::SizeStep(kind, false));
    assert_eq!(smaller, Outcome::Size(kind, Size::Custom(640)));
    let larger = panel.click(Part::SizeStep(kind, true));
    assert_eq!(larger, Outcome::Size(kind, Size::Custom(1024)));
}

#[test]
fn arrows_move_between_sizes_and_tab_reaches_the_steps() {
    let kind = Kind::Picture;
    let mut panel = panel(pictures(Size::Hd));
    assert!(panel.focus_part(Part::Size(kind, 3)));
    assert_eq!(panel.key(PanelKey::Left), Outcome::Size(kind, Size::FullHd));
    assert_eq!(panel.focus, Part::Size(kind, 2));
    panel.key(PanelKey::Right);
    assert_eq!(
        panel.key(PanelKey::Right),
        Outcome::Size(kind, Size::Custom(1280))
    );
    assert_eq!(panel.key(PanelKey::Right), Outcome::None);
    assert_eq!(panel.focus, Part::Size(kind, 4));
    panel.update(pictures(Size::Custom(1280)));
    tab(&mut panel);
    assert_eq!(panel.focus, Part::SizeStep(kind, false));
    tab(&mut panel);
    assert_eq!(panel.focus, Part::SizeStep(kind, true));
}

#[test]
fn a_step_keeps_the_focus_when_it_reaches_the_end_of_the_list() {
    let kind = Kind::Picture;
    for (from, larger, end) in [(5120, true, 7680), (480, false, 320)] {
        let step = Part::SizeStep(kind, larger);
        let mut panel = panel(pictures(Size::Custom(from)));
        assert!(panel.focus_part(step));
        let outcome = panel.key(PanelKey::Activate);
        assert_eq!(outcome, Outcome::Size(kind, Size::Custom(end)));
        panel.update(pictures(Size::Custom(end)));
        assert_eq!(panel.focus, step);
        assert_eq!(panel.key(PanelKey::Activate), Outcome::None);
        // From there Tab goes on.
        tab(&mut panel);
        assert_ne!(panel.focus, step);
    }
}

#[test]
fn the_sizes_are_named_with_their_group() {
    let panel = panel(sized(Kind::Video, Format::Mp4, Size::Custom(1600)));
    let size = part(&panel, Part::Size(Kind::Video, 2));
    assert_eq!(size.name, "Video (1), Size, 1080p");
    let step = |larger| part(&panel, Part::SizeStep(Kind::Video, larger)).name;
    let smaller = "Video (1), Size, Smaller, Longest side: 1280 px";
    assert_eq!(step(false), smaller);
    let larger = "Video (1), Size, Larger, Longest side: 1920 px";
    assert_eq!(step(true), larger);
    // At an end there is no side to lead to: the one of now is said.
    let panel = self::panel(sized(Kind::Video, Format::Mp4, Size::Custom(7680)));
    let name = part(&panel, Part::SizeStep(Kind::Video, true)).name;
    assert_eq!(name, "Video (1), Size, Larger, Longest side: 7680 px");
}

#[test]
fn a_step_of_custom_has_its_new_side_said_once() {
    let kind = Kind::Picture;
    let mut panel = panel(pictures(Size::Custom(1920)));
    let mut said = |view: View| panel.update(view);
    let smaller = vec!["Longest side: 1600 px".to_owned()];
    assert_eq!(said(pictures(Size::Custom(1600))), smaller);
    // The same view again says nothing, and neither does anything that leaves the side as it was.
    assert_eq!(said(pictures(Size::Custom(1600))), Vec::<String>::new());
    // Another choice says itself: its button is the one that is pressed.
    for size in [Size::FullHd, Size::Custom(1920), Size::Original] {
        assert_eq!(said(pictures(size)), Vec::<String>::new(), "{size:?}");
    }
    assert_eq!(
        panel.custom_sides(),
        Vec::<(BlockId, String)>::new(),
        "{kind:?}"
    );
}

#[test]
fn the_sizes_fit_in_every_language() {
    let narrowest = PlaylistPanel::width_for(200.0);
    for (code, _) in UI_LANGUAGES {
        for width in [SETTINGS_W, narrowest] {
            let texts = texts();
            set_language(code);
            let view = pictures(Size::Custom(7680));
            let panel = ConvertPanel::new(view, width, HEIGHT, texts);
            let mut parts = size_buttons(&panel);
            for p in &parts {
                assert!(p.rect.w >= natural(&p.text), "{code} {width} {p:?}");
            }
            parts.extend(size_steps(&panel));
            let mut rects: Vec<_> = parts.iter().map(|p| p.rect).collect();
            let line = longest_line(&panel).unwrap();
            rects.push(line.rect);
            for (i, a) in rects.iter().enumerate() {
                assert!(a.x >= SETTINGS_PAD, "{code} {width} {a:?}");
                assert!(a.right() <= width - SETTINGS_PAD + 0.01, "{code} {a:?}");
                for b in &rects[i + 1..] {
                    let apart = a.right() <= b.x + 0.01
                        || b.right() <= a.x + 0.01
                        || a.bottom() <= b.y + 0.01
                        || b.bottom() <= a.y + 0.01;
                    assert!(apart, "{code} {width} {a:?} {b:?}");
                }
            }
            // A line is cut where it does not fit: else it is wrapped, as tall as it needs.
            match line.kind {
                BlockKind::Line => assert!(
                    line.rect.w >= natural(&line.text),
                    "{code} {width} {line:?}"
                ),
                BlockKind::Note => assert!(
                    line.rect.h >= note_height(&line.text, line.rect.w),
                    "{code} {width} {line:?}"
                ),
                other => panic!("{other:?}"),
            }
        }
    }
}
