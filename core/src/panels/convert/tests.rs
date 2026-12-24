use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use super::*;
use crate::convert::{
    Choice, Destination, Failure, Format, Group, Kind, Loss, Phase, Progress, Quality, Refusal,
    Summary, View, Warning,
};
use crate::panels::tests::{set_language, setting, t};
use crate::panels::{PanelKey, playlist::PlaylistPanel};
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
        },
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
    panel.update(view);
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
    assert_eq!(panel.focus, Part::Again);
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
    assert_eq!(part(&panel, Part::Failure(1)).name, "b.mp3");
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
    assert!(ids(&panel).contains(&panel.focus));
    assert_ne!(panel.focus, Part::Close);

    // While running only the numbers and the name change.
    panel.update(running(1));
    panel.key(PanelKey::Tab { backwards: false });
    panel.update(running(2));
    assert_eq!(panel.focus, Part::Cancel);
    assert_eq!(says(&panel, "2 of 48"), 2);
    assert_eq!(measured.get(), before);
}
