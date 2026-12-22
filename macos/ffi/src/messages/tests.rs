use super::*;
use crate::strings::{Lang, set_language};

#[test]
fn the_texts_use_the_words_handed_over() {
    set_language(Lang::En);
    assert_eq!(speed_text(0.75), "Speed 0.75×");
    assert_eq!(speed_label_text(1.0), "Normal");
    assert_eq!(speed_label_text(1.25), "1.25×");
    assert_eq!(volume_text(99.6), "Volume 100 %");
    assert_eq!(seek_offset_text(-10.0), "−10 s");
    assert_eq!(chapter_text(2, "Intro".into()), "Chapter 3: Intro");
    assert_eq!(delay_text(-50), "−50 ms");
    assert_eq!(resume_text(65.0), "Resumed from 01:05");
    assert_eq!(remaining_time_text(90.0), "−1:30");
    assert_eq!(clock_text(3725.0), "1:02:05");
    assert_eq!(
        track_label_text(Some("Commentary".into()), None, 1),
        "Commentary"
    );
    assert_eq!(track_label_text(None, Some("ita".into()), 1), "Italian");
    assert_eq!(track_label_text(None, None, 3), "Track 3");
    assert_eq!(language_name_text("xx".into()), None);
    assert_eq!(needs_memory_text(5.5), "needs a Mac with 5.5 GB of memory");
    assert_eq!(audio_window_title_text("Song".into(), None), None);
}

#[test]
fn every_word_has_an_id_the_app_can_look_up() {
    let ids = message_word_ids();
    assert_eq!(ids.len(), lanterna_core::common::messages::Word::ALL.len());
    assert!(ids.contains(&"decimal_separator".to_string()));
}
