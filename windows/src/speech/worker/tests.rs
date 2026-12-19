use super::*;
use crate::strings::Lang;
use lanterna_core::speech::{SubtitleCache, cache_key_for_file};

#[test]
fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
    strings::set_language(Lang::En);
    let text = confirm_text(
        &[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO],
        Path::new("C:/Users/x/AppData/Local/Lanterna/models"),
    );
    assert!(text.contains("20 MB") && text.contains("574 MB"), "{text}");
    assert!(
        text.contains("594 MB"),
        "the total is the sum of the sizes: {text}"
    );
    assert!(
        text.contains("C:/Users/x/AppData/Local/Lanterna/models"),
        "{text}"
    );
    let fast = confirm_text(&[&catalog::WHISPER_SMALL], Path::new("D:/m"));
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
fn an_empty_cache_reports_nothing_and_a_filled_one_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("film.mkv");
    std::fs::write(&media, b"x").unwrap();
    let dirs = Dirs {
        models: dir.path().join("models"),
        subtitles: dir.path().join("subtitles"),
        data: dir.path().to_path_buf(),
    };
    let events = Events::new();
    check_cache(&events, &dirs, &media, "film.mkv", 0, None);
    assert!(events.drain().is_empty());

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
    check_cache(&events, &dirs, &media, "film.mkv", 0, None);
    let found = events.drain();
    assert!(
        matches!(found.as_slice(), [CoreEvent::Speech(SpeechEvent::Cached { language: Some(l), .. })] if l == "it"),
        "{found:?}"
    );
    // Another audio track or a forced language is another entry.
    check_cache(&events, &dirs, &media, "film.mkv", 1, None);
    check_cache(&events, &dirs, &media, "film.mkv", 0, Some("en"));
    assert!(events.drain().is_empty());
}
