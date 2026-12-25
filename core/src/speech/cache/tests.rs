use super::*;

fn open(dir: &Path) -> SubtitleCache {
    SubtitleCache::open(dir, "abc", Path::new("C:/films/a.mkv"))
}

#[test]
fn a_partly_done_chunk_covers_only_the_done_stretches_and_a_retry_replaces_its_cues() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    // Lines at 2 s and 12 s; the one at 12 s could not be translated and keeps its original text.
    c.add_chunk_ranges(
        &[(0.0, 11.5), (14.0, 30.0)],
        vec![
            Cue::new(2.0, 4.0, "Ciao"),
            Cue::new(12.0, 13.0, "Hello again"),
        ],
    )
    .unwrap();
    assert_eq!(c.covered(), [(0.0, 11.5), (14.0, 30.0)]);
    assert!(!c.is_complete(30.0));
    // The retry covers the gap and replaces the original with the translation.
    c.remove_cues_in((11.5, 14.0));
    c.add_chunk_ranges(&[(11.5, 14.0)], vec![Cue::new(12.0, 13.0, "Di nuovo")])
        .unwrap();
    assert!(c.is_complete(30.0));
    let texts: Vec<_> = c.cues().iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["Ciao", "Di nuovo"]);
    assert!(c.add_chunk_ranges(&[(5.0, 5.0)], vec![]).is_err());
    assert!(c.add_chunk_ranges(&[], vec![]).is_ok());
}

#[test]
fn key_is_stable_and_depends_on_every_input() {
    let p = Path::new("/films/a.mkv");
    let base = cache_key(p, 10, 20, 1, "auto");
    assert_eq!(base, cache_key(p, 10, 20, 1, "auto"));
    assert_eq!(base, cache_key(p, 10, 20, 1, "  AUTO "));
    assert_eq!(base, cache_key(p, 10, 20, 1, ""));
    assert_eq!(base.len(), 16);
    for other in [
        cache_key(Path::new("/films/b.mkv"), 10, 20, 1, "auto"),
        cache_key(p, 11, 20, 1, "auto"),
        cache_key(p, 10, 21, 1, "auto"),
        cache_key(p, 10, 20, 2, "auto"),
        cache_key(p, 10, 20, 1, "it"),
    ] {
        assert_ne!(base, other);
    }
    // The language tag is case-insensitive.
    assert_eq!(
        cache_key(Path::new("x"), 1, 2, 3, "en"),
        cache_key(Path::new("x"), 1, 2, 3, "EN")
    );
}

#[cfg(windows)]
#[test]
fn key_ignores_path_case_on_windows() {
    assert_eq!(
        cache_key(Path::new("C:/Films/A.mkv"), 1, 2, 1, "it"),
        cache_key(Path::new("c:\\films\\a.MKV"), 1, 2, 1, "it")
    );
}

#[test]
fn key_for_a_real_file_changes_with_its_content_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("a.mkv");
    std::fs::write(&f, b"one").unwrap();
    let k1 = cache_key_for_file(&f, 1, "auto").unwrap();
    assert_eq!(k1, cache_key_for_file(&f, 1, "auto").unwrap());
    std::fs::write(&f, b"longer").unwrap();
    assert_ne!(k1, cache_key_for_file(&f, 1, "auto").unwrap());
    assert!(cache_key_for_file(&dir.path().join("missing.mkv"), 1, "auto").is_err());
}

#[test]
fn chunks_are_stored_merged_and_reloaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = open(dir.path());
    assert!(cache.covered().is_empty() && cache.cues().is_empty());
    cache.lock_language("en");
    cache.set_model("small");
    cache
        .add_chunk((30.0, 60.0), vec![Cue::new(31.0, 33.0, "Second")])
        .unwrap();
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "First")])
        .unwrap();
    cache.add_chunk((70.0, 90.0), vec![]).unwrap();
    assert_eq!(cache.covered(), [(0.0, 60.0), (70.0, 90.0)]);
    assert!(cache.srt_path().is_file());

    let again = open(dir.path());
    assert_eq!(again.covered(), [(0.0, 60.0), (70.0, 90.0)]);
    assert_eq!(
        again
            .cues()
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["First", "Second"]
    );
    assert_eq!(
        (again.language(), again.locked_language(), again.model()),
        (Some("en"), Some("en"), "small")
    );
    assert!(
        std::fs::read_to_string(again.srt_path())
            .unwrap()
            .contains("00:00:31,000 --> 00:00:33,000")
    );
}

#[test]
fn redoing_a_chunk_does_not_duplicate_cues() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = open(dir.path());
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")])
        .unwrap();
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.1, 2.1, "Hi")])
        .unwrap();
    assert_eq!(cache.cues().len(), 1);
}

#[test]
fn completeness_from_ranges_or_flag() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = open(dir.path());
    cache.add_chunk((0.0, 50.0), vec![]).unwrap();
    assert!(!cache.is_complete(100.0));
    cache.add_chunk((50.0, 99.9), vec![]).unwrap();
    assert!(cache.is_complete(100.0));
    assert!(!cache.is_complete(0.0) && !cache.is_complete(f64::NAN));
    let dir2 = tempfile::tempdir().unwrap();
    let mut flagged = open(dir2.path());
    flagged.mark_complete().unwrap();
    assert!(open(dir2.path()).is_complete(5000.0));
}

#[test]
fn bad_ranges_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = open(dir.path());
    assert!(cache.add_chunk((5.0, 5.0), vec![]).is_err());
    assert!(cache.add_chunk((0.0, f64::NAN), vec![]).is_err());
}

#[test]
fn corrupt_or_old_sidecars_start_over() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = open(dir.path());
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")])
        .unwrap();
    let json = dir.path().join("abc.json");

    std::fs::write(&json, b"{not json").unwrap();
    assert!(open(dir.path()).covered().is_empty());
    std::fs::write(&json, br#"{"version":99,"source":"","language":null,"model":"","covered":[[0,30]],"complete":false}"#).unwrap();
    assert!(open(dir.path()).covered().is_empty());
    // Valid sidecar but the SRT is gone: the coverage would lie, so start over.
    cache.add_chunk((0.0, 30.0), vec![]).unwrap();
    std::fs::remove_file(dir.path().join("abc.srt")).unwrap();
    assert!(open(dir.path()).covered().is_empty());
    // Starting over then works and replaces the broken files.
    let mut fresh = open(dir.path());
    fresh.add_chunk((0.0, 10.0), vec![]).unwrap();
    assert_eq!(open(dir.path()).covered(), [(0.0, 10.0)]);
}

#[test]
fn space_used_and_remove_all() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("subtitles");
    assert_eq!(SubtitleCache::space_used(&sub), 0);
    let mut cache = SubtitleCache::open(&sub, "k", Path::new("a.mkv"));
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")])
        .unwrap();
    assert!(SubtitleCache::space_used(&sub) > 0);
    SubtitleCache::remove_all(&sub).unwrap();
    assert!(!sub.exists());
    SubtitleCache::remove_all(&sub).unwrap();
}

/// Adds a chunk of `secs` seconds starting at `start`, heard in `language`, with one line when `text` is set.
fn heard(
    cache: &mut SubtitleCache,
    start: f64,
    language: Option<&str>,
    text: Option<&str>,
) -> Vec<(f64, f64)> {
    let range = (start, start + 30.0);
    let cues: Vec<Cue> = text
        .map(|t| Cue::new(start + 1.0, start + 2.0, t))
        .into_iter()
        .collect();
    let redo = cache.note_heard(range, language, !cues.is_empty());
    cache.add_chunk(range, cues).unwrap();
    redo
}

#[test]
fn one_early_chunk_does_not_fix_the_language_and_the_chunks_heard_wrong_are_done_again() {
    // 1917, Italian audio: a chunk of a shouted name and noise is heard as English first.
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    assert!(heard(&mut c, 0.0, None, None).is_empty());
    assert!(heard(&mut c, 30.0, None, Some(".")).is_empty());
    assert!(heard(&mut c, 60.0, Some("en"), Some("Blake. Blake. - Excuse me.")).is_empty());
    // One chunk is not enough to show a language, let alone to fix it.
    assert_eq!((c.language(), c.locked_language()), (None, None));
    assert!(heard(&mut c, 90.0, Some("it"), Some("Scelga un uomo.")).is_empty());
    assert!(heard(&mut c, 120.0, Some("it"), Some("Non perdete tempo!")).is_empty());
    assert_eq!((c.language(), c.locked_language()), (Some("it"), None));
    assert!(heard(&mut c, 150.0, None, None).is_empty());
    // The third Italian chunk settles it; the English one and the unsure one with a line are done again.
    assert_eq!(
        heard(&mut c, 180.0, Some("it"), Some("Sì, sergente.")),
        [(30.0, 60.0), (60.0, 90.0)]
    );
    assert_eq!(
        (c.language(), c.locked_language()),
        (Some("it"), Some("it"))
    );
    assert_eq!(c.covered(), [(0.0, 30.0), (90.0, 210.0)]);
    let texts: Vec<_> = c.cues().iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        texts,
        ["Scelga un uomo.", "Non perdete tempo!", "Sì, sergente."]
    );
    // Settled for good, also after reopening: later chunks no longer vote.
    assert!(heard(&mut c, 210.0, Some("en"), Some("Okay.")).is_empty());
    let again = open(dir.path());
    assert_eq!(
        (again.language(), again.locked_language()),
        (Some("it"), Some("it"))
    );
    assert_eq!(again.covered(), [(0.0, 30.0), (90.0, 240.0)]);
}

#[test]
fn the_language_is_settled_only_when_three_quarters_of_the_chunks_agree() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    for (i, l) in ["it", "en", "it", "en", "it"].into_iter().enumerate() {
        heard(&mut c, i as f64 * 30.0, Some(l), Some("words"));
    }
    // 3 of 5 is not enough; the leader is shown.
    assert_eq!((c.language(), c.locked_language()), (Some("it"), None));
    heard(&mut c, 150.0, Some("it"), Some("words"));
    assert_eq!(c.locked_language(), None);
    // 5 of 7 is not either; 6 of 8 is.
    heard(&mut c, 180.0, Some("it"), Some("words"));
    assert_eq!(c.locked_language(), None);
    let redo = heard(&mut c, 210.0, Some("it"), Some("words"));
    assert_eq!(c.locked_language(), Some("it"));
    assert_eq!(redo, [(30.0, 60.0), (90.0, 120.0)]);
}

#[test]
fn a_tie_shows_no_language_and_a_chosen_language_is_settled_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    for (i, l) in ["en", "en", "it", "it"].into_iter().enumerate() {
        heard(&mut c, i as f64 * 30.0, Some(l), Some("words"));
    }
    // After en, en the leader is shown; the tie keeps it until one leads again.
    assert_eq!((c.language(), c.locked_language()), (Some("en"), None));
    c.lock_language("de");
    assert_eq!(c.locked_language(), Some("de"));
    assert!(c.note_heard((120.0, 150.0), Some("it"), true).is_empty());
    assert_eq!(c.locked_language(), Some("de"));
}

#[test]
fn an_entry_saved_before_the_vote_detects_again() {
    let dir = tempfile::tempdir().unwrap();
    open(dir.path())
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")])
        .unwrap();
    let json = dir.path().join("abc.json");
    std::fs::write(&json, br#"{"version":1,"source":"","language":"en","model":"m","covered":[[0,30]],"complete":false}"#).unwrap();
    let c = open(dir.path());
    assert_eq!(
        (c.language(), c.locked_language(), c.covered()),
        (Some("en"), None, &[(0.0, 30.0)][..])
    );
}

#[test]
fn subtracting_a_range() {
    assert_eq!(
        subtract(&[(0.0, 100.0)], (30.0, 60.0)),
        [(0.0, 30.0), (60.0, 100.0)]
    );
    assert_eq!(
        subtract(&[(0.0, 30.0), (60.0, 90.0)], (30.0, 60.0)),
        [(0.0, 30.0), (60.0, 90.0)]
    );
    assert_eq!(subtract(&[(0.0, 30.0)], (0.0, 30.0)), []);
    assert_eq!(subtract(&[(10.0, 50.0)], (0.0, 20.0)), [(20.0, 50.0)]);
}

#[test]
fn the_translation_entry_depends_on_target_and_source() {
    assert_eq!(translation_cache_tag("IT", "gen"), "tr-it-gen");
    assert_ne!(
        translation_cache_tag("it", "emb3"),
        translation_cache_tag("it", "emb4")
    );
    // A generated source is told apart by the key of its own entry (spoken language, audio track).
    assert_ne!(
        translation_cache_tag("it", "0123456789abcdef"),
        translation_cache_tag("it", "fedcba9876543210")
    );
    assert_ne!(
        crate::speech::source::external_file_tag(std::path::Path::new("/a.srt")),
        crate::speech::source::external_file_tag(std::path::Path::new("/b.srt"))
    );
}

#[test]
fn an_edited_subtitle_file_is_translated_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.srt");
    std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let first = crate::speech::source::external_file_tag(&file);
    assert_eq!(
        first,
        crate::speech::source::external_file_tag(&file),
        "stable while the file does not change"
    );
    std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello there\n\n").unwrap();
    assert_ne!(
        first,
        crate::speech::source::external_file_tag(&file),
        "the size changed"
    );
    // Same size, later modification time.
    let second = crate::speech::source::external_file_tag(&file);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3600))
        .unwrap();
    assert_ne!(
        second,
        crate::speech::source::external_file_tag(&file),
        "the modification time changed"
    );
}

#[test]
fn a_translation_is_found_only_when_its_entry_has_cues_and_says_whether_it_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let (subs, media) = (dir.path().join("subs"), dir.path().join("film.mkv"));
    std::fs::write(&media, b"video").unwrap();
    assert_eq!(
        lookup_translation(&subs, &media, "it", "e3", 60.0),
        None,
        "no entry yet"
    );
    let key = cache_key_for_file(&media, 0, &translation_cache_tag("it", "e3")).unwrap();
    let mut cache = SubtitleCache::open(&subs, &key, &media);
    assert_eq!(
        lookup_translation(&subs, &media, "it", "e3", 60.0),
        None,
        "an entry without cues is no hit"
    );
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Ciao")])
        .unwrap();
    let (srt, complete) = lookup_translation(&subs, &media, "it", "e3", 60.0).unwrap();
    assert!(srt.is_file() && !complete, "half of the file is covered");
    assert_eq!(
        lookup_translation(&subs, &media, "it", "e4", 60.0),
        None,
        "another source is another entry"
    );
    assert_eq!(
        lookup_translation(&subs, &media, "fr", "e3", 60.0),
        None,
        "another target is another entry"
    );
    cache.add_chunk((30.0, 60.0), vec![]).unwrap();
    assert!(
        lookup_translation(&subs, &media, "it", "e3", 60.0)
            .unwrap()
            .1,
        "the whole file is covered"
    );
}

#[test]
fn opening_an_entry_removes_old_temporary_files_of_cut_short_saves() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("abc.srt.4242-1.tmp");
    let fresh = dir.path().join("abc.json.4242-2.tmp");
    let entry = dir.path().join("keep.srt");
    for f in [&old, &fresh, &entry] {
        std::fs::write(f, b"x").unwrap();
    }
    let two_hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(two_hours_ago)
        .unwrap();
    let _ = open(dir.path());
    assert!(!old.exists(), "an old leftover goes");
    assert!(
        fresh.exists(),
        "a fresh one may belong to a save in progress"
    );
    assert!(entry.exists());
}

#[test]
fn overlapping_ranges_count_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = open(dir.path());
    assert_eq!(c.percent(400.0), 0);
    c.add_chunk((0.0, 100.0), vec![]).unwrap();
    c.add_chunk((50.0, 150.0), vec![]).unwrap();
    assert_eq!(c.percent(400.0), 37);
    assert_eq!(c.percent(100.0), 100, "covered to the end");
    for unknown in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(c.percent(unknown), 0, "{unknown}");
    }
    // Almost everything, with a hole: a partial entry never says 100.
    c.add_chunk((151.0, 400.0), vec![]).unwrap();
    assert_eq!(c.percent(400.0), 99);
    c.mark_complete().unwrap();
    assert_eq!(c.percent(400.0), 100);
    assert_eq!(c.percent(0.0), 100, "complete whatever the duration");
}
