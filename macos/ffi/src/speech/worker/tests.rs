use super::*;
use lanterna_core::speech::{SubtitleCache, cache_key_for_file};
use crate::strings::Lang;

#[test]
fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
    strings::set_language(Lang::En);
    let text = confirm_text(
        &[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO],
        Path::new("/home/x/.local/share/Lanterna/models"),
    );
    assert!(text.contains("20 MB") && text.contains("574 MB"), "{text}");
    assert!(
        text.contains("594 MB"),
        "the total is the sum of the sizes: {text}"
    );
    assert!(
        text.contains("/home/x/.local/share/Lanterna/models"),
        "{text}"
    );
    let fast = confirm_text(&[&catalog::WHISPER_SMALL], Path::new("/m"));
    assert!(fast.contains("190 MB") && !fast.contains("574"), "{fast}");
    assert_ne!(
        confirm_text(&[&catalog::WHISPER_TURBO], Path::new("m")),
        confirm_text(&[&catalog::WHISPER_SMALL], Path::new("m")),
        "the model is named by its kind"
    );
}

#[test]
fn a_stopped_handle_kills_the_server_slot() {
    let handle = Handle::new();
    assert!(!handle.stop.load(Ordering::SeqCst));
    handle.cancel();
    assert!(handle.stop.load(Ordering::SeqCst) && !handle.slot.is_running());
}

#[test]
fn every_lookup_answers_and_only_a_filled_cache_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("film.mkv");
    std::fs::write(&media, b"x").unwrap();
    let dirs = Dirs {
        models: dir.path().join("models"),
        subtitles: dir.path().join("subtitles"),
        data: dir.path().to_path_buf(),
    };
    let events = Events::new();
    let missed = |found: &[SpeechEvent]| {
        matches!(
            found,
            [SpeechEvent::Cached {
                srt: None,
                language: None,
                file: 7,
                ..
            }]
        )
    };
    // No folder yet: the answer says there is nothing.
    check_cache(&events, &dirs, &media, "film.mkv", 7, 0, None);
    let found = events.take();
    assert!(missed(&found), "{found:?}");

    let key = cache_key_for_file(&media, 0, "auto").unwrap();
    std::fs::create_dir_all(&dirs.subtitles).unwrap();
    let mut cache = SubtitleCache::open(&dirs.subtitles, &key, &media);
    cache.lock_language("it");
    cache.set_model("m");
    cache
        .add_chunk(
            (0.0, 30.0),
            vec![lanterna_core::speech::Cue::new(1.0, 2.0, "Ciao")],
        )
        .unwrap();
    check_cache(&events, &dirs, &media, "film.mkv", 7, 0, None);
    let found = events.take();
    assert!(
        matches!(found.as_slice(), [SpeechEvent::Cached { srt: Some(_), language: Some(l), file: 7, .. }] if l == "it"),
        "{found:?}"
    );
    // Another audio track or a forced language is another entry.
    check_cache(&events, &dirs, &media, "film.mkv", 7, 1, None);
    let found = events.take();
    assert!(missed(&found), "{found:?}");
    check_cache(&events, &dirs, &media, "film.mkv", 7, 0, Some("en"));
    let found = events.take();
    assert!(missed(&found), "{found:?}");
}
