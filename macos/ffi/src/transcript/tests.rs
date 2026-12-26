use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog;

use super::*;
use crate::speech_ctl::tests::{Bench, bench, write_sound};
use crate::strings::{Lang, set_language};

struct Flat;

impl TextMeasurer for Flat {
    fn measure(&self, _: String, _: f64) -> f64 {
        20.0
    }
}

fn flat() -> Arc<dyn TextMeasurer> {
    Arc::new(Flat)
}

impl Bench {
    /// Refreshes the panel until `done` holds.
    fn panel(&self, what: &str, done: impl Fn(&TranscriptSnapshot) -> bool) -> TranscriptSnapshot {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.controller.transcript_refresh(flat());
            let shown = self.controller.transcript_snapshot().unwrap();
            if done(&shown) {
                return shown;
            }
            assert!(Instant::now() < deadline, "{what}: {shown:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn sound(&self) -> PathBuf {
        let media = self.dir.path().join("a.wav");
        write_sound(&media);
        media
    }
}

fn says(shown: &TranscriptSnapshot, id: &'static str) -> bool {
    let text = strings::by_id(id).to_string();
    shown
        .note
        .as_ref()
        .is_some_and(|note| note.message == TranscriptMessage::Text { text })
}

fn parts(shown: &TranscriptSnapshot) -> Vec<TranscriptPart> {
    shown.buttons.iter().map(|b| b.part).collect()
}

#[test]
fn the_transcript_reaches_swift() {
    set_language(Lang::En);
    let Some(bench) = bench() else { return };
    if catalog::whisper_runtime().is_none() {
        return;
    }
    assert!(bench.controller.transcript_snapshot().is_none());
    bench.controller.transcript_open(432.0, 320.0);
    let media = bench.sound();
    bench.open(&media);
    let empty = bench.panel("nothing was transcribed yet", |p| {
        says(p, "transcript_empty")
    });
    assert_eq!(
        parts(&empty),
        [TranscriptPart::Language, TranscriptPart::Start]
    );
    assert_eq!(empty.lines, 0);
    let offer = bench.controller.transcript_save_begin();
    assert_eq!(offer, None, "there is nothing to save");

    // Text recognized before, by either feature, shows without asking.
    bench.saved_for(&media);
    bench.open(&media);
    let shown = bench.panel("the saved lines show", |p| p.lines == 1);
    assert_eq!(shown.rows[0].text, "Hello");
    assert_eq!(shown.rows[0].time, "00:01");
    assert!(parts(&shown).contains(&TranscriptPart::Save));

    // A click on the line seeks to it.
    let line = TranscriptPart::Line { index: 0 };
    assert_eq!(
        bench.controller.transcript_click(line),
        TranscriptCommand::Seek { seconds: 1.0 }
    );
    let row = &shown.rows[0].frame;
    let (x, y) = (row.x + 4.0, row.y + 4.0);
    assert_eq!(
        bench
            .controller
            .transcript_hover(Some(LayoutPoint { x, y })),
        Some(line)
    );
    bench.controller.transcript_press(x, y);
    assert_eq!(
        bench.controller.transcript_release(x, y),
        TranscriptCommand::Seek { seconds: 1.0 }
    );
    // The keyboard in the panel goes with a press anywhere on it: on a line, on an empty place.
    for (x, y) in [(x, y), (1.0, 319.0)] {
        assert!(bench.controller.transcript_enter(false, flat()));
        let focused = bench.controller.transcript_snapshot().unwrap().focus;
        assert!(focused.is_some());
        bench.controller.transcript_press(x, y);
        let shown = bench.controller.transcript_snapshot().unwrap();
        assert_eq!(shown.focus, None);
        bench.controller.transcript_release(-1.0, -1.0);
    }
    let copied = bench.controller.transcript_click(TranscriptPart::Copy);
    assert!(matches!(copied, TranscriptCommand::Copy { text } if text.contains("Hello")));
    let notice = bench
        .controller
        .transcript_notice(TranscriptNotice::Copied, flat());
    assert!(notice.shown);
    assert_eq!(notice.text, strings::by_id("transcript_copied"));

    // Save writes what the panel had, beside the audio file.
    let offer = bench.controller.transcript_save_begin().unwrap();
    assert_eq!(offer.name, "a.txt");
    assert_eq!(offer.folder.as_deref(), bench.dir.path().to_str());
    assert_eq!(bench.controller.transcript_save_begin(), None);
    let target = bench.dir.path().join("a.txt");
    let path = Some(target.to_string_lossy().into_owned());
    assert_eq!(
        bench.controller.transcript_save_finish(path),
        Some(TranscriptNotice::Saved)
    );
    assert!(std::fs::read_to_string(target).unwrap().contains("Hello"));
    assert!(bench.controller.transcript_save_begin().is_some());
    assert_eq!(bench.controller.transcript_save_finish(None), None);
    // A folder in the way: the save fails and says so.
    let gone = bench.dir.path().join("taken.txt");
    std::fs::create_dir(&gone).unwrap();
    assert!(bench.controller.transcript_save_begin().is_some());
    assert_eq!(
        bench
            .controller
            .transcript_save_finish(Some(gone.to_string_lossy().into_owned())),
        Some(TranscriptNotice::SaveFailed)
    );

    // The next file forgets the lines, and says so to the window.
    bench.host.changed.lock().unwrap().clear();
    bench.controller.opening();
    assert!(bench.host.changed.lock().unwrap().contains(&true));
    bench.controller.closed();
    bench.panel("nothing is loaded", |p| p.lines == 0);
    bench.controller.transcript_close();
    assert!(bench.controller.transcript_snapshot().is_none());
}

#[test]
fn events_reach_their_owner() {
    set_language(Lang::En);
    let Some(bench) = bench() else { return };
    if catalog::whisper_runtime().is_none() {
        return;
    }
    bench.controller.transcript_open(432.0, 320.0);
    let media = bench.sound();
    bench.open(&media);
    bench.panel("the file can be transcribed", |p| {
        says(p, "transcript_empty")
    });

    // No ffmpeg: the run of the transcript fails, and only its panel says so.
    let start = bench.controller.transcript_click(TranscriptPart::Start);
    assert_eq!(start, TranscriptCommand::Nothing);
    let failed = TranscriptMessage::Failed {
        text: strings::by_id("transcript_failed").to_string(),
        fail: Some(SpeechFail::MissingFfmpeg),
    };
    bench.panel("the failure shows in the panel", |p| {
        p.note.as_ref().is_some_and(|n| n.message == failed)
    });
    assert!(bench.host.said.lock().unwrap().is_empty());

    // And the run of the subtitles fails on the screen, not in the panel.
    bench.wait("subtitles can be generated", |b| {
        b.controller.menu_state().can_generate
    });
    bench.controller.toggle_generation();
    let message = SpeechMessage::Failed {
        fail: SpeechFail::MissingFfmpeg,
    };
    bench.wait("the subtitles tell their own", |b| {
        b.host.said.lock().unwrap().last() == Some(&message)
    });
    let shown = bench.panel("the panel keeps its own", |_| true);
    assert_eq!(shown.note.map(|n| n.message), Some(failed));
}
