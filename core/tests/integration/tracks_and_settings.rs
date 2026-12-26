//! Track choice, per-file preferences, subtitles, cover art and live settings.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::support::*;
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::{
    CoreError, MediaKind, Player, PlayerConfig, ResumeStore, Settings, SubtitleMode, SubtitleSize,
    ThumbnailGenerator, TrackKind,
};

#[test]
fn track_choice_is_applied_on_file_loaded() {
    run_mpv(90, |dll| {
        // English audio preferred, Italian subtitles wanted: the audio is not Italian, so auto shows them.
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let id_of = |lang: &str| {
            info.tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some(lang))
                .unwrap()
                .id
        };
        let sub_id = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle)
            .unwrap()
            .id;
        wait_for(10, "eng audio + ita sub", || {
            let s = f.player.state();
            s.audio_track == Some(id_of("eng")) && s.subtitle_track == Some(sub_id)
        });
        f.player.shutdown();

        // Italian audio preferred: the auto mode shows no subtitle.
        let f = start(&dll, |c| c.settings.audio_languages = vec!["it".into()]);
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let ita = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita"))
            .unwrap()
            .id;
        wait_for(10, "ita audio", || {
            f.player.state().audio_track == Some(ita)
        });
        wait_for(10, "no subtitle", || {
            f.player.state().subtitle_track.is_none()
        });
        f.player.shutdown();

        // Always: subtitle shown whatever the audio.
        let f = start(&dll, |c| {
            c.settings.audio_languages = vec!["it".into()];
            c.settings.subtitle_mode = SubtitleMode::Always;
        });
        open_and_wait(&f, "multi-audio-subs.mkv");
        wait_for(10, "subtitle on", || {
            f.player.state().subtitle_track.is_some()
        });
        f.player.select_subtitle(None).unwrap();
        wait_for(10, "subtitle off", || {
            f.player.state().subtitle_track.is_none()
        });
        f.player.shutdown();
    });
}

#[test]
fn the_sound_being_heard_is_told_by_its_stream() {
    run_mpv(90, |dll| {
        let f = start(&dll, |_| {});
        assert_eq!(f.player.heard_audio(), None);
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let audio = info.tracks.iter().filter(|t| t.kind == TrackKind::Audio);
        // The first stream is the picture.
        for (stream, track) in (1..).zip(audio) {
            f.player.select_audio(track.id).unwrap();
            wait_for(10, "the chosen track", || {
                f.player
                    .heard_audio()
                    .is_some_and(|heard| heard.1 == Some(stream))
            });
        }
        let paths = f.player.heard_audio().unwrap().0;
        assert_eq!(paths.len(), 1, "{paths:?}");
        assert!(paths[0].ends_with("multi-audio-subs.mkv"), "{paths:?}");
        f.player.shutdown();
    });
}

#[test]
fn file_preferences_restore_with_position_memory_off() {
    run_mpv(60, |dll| {
        let media = "multi-audio-subs.mkv";
        if !sample_or_skip(media, true) {
            return;
        }
        let f = start(&dll, |c| {
            c.settings.remember_position = false;
            c.settings.subtitle_mode = SubtitleMode::Always;
        });
        let info = open_and_wait(&f, media);
        let ita = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita"))
            .unwrap()
            .id;
        f.player.select_audio(ita).unwrap();
        f.player.select_subtitle(None).unwrap();
        f.player.set_subtitle_delay(-0.25).unwrap();
        f.player.set_audio_delay(0.125).unwrap();
        assert!(f.player.set_rotation(45).is_err());
        f.player.set_rotation(90).unwrap();
        let prefs = f.player.file_preferences();
        assert_eq!(prefs.sub_delay, Some(-0.25));
        assert_eq!(prefs.audio_delay, Some(0.125));
        assert_eq!(prefs.rotation, Some(90));
        assert!(ResumeStore::load(f.data.path()).is_empty());
        f.player.shutdown();
        assert_eq!(
            ResumeStore::load(f.data.path()).preferences(&sample(media, true)),
            prefs
        );

        let mut cfg = PlayerConfig::new(dll, f.data.path().to_path_buf());
        cfg.settings.audio_languages = vec!["en".into()];
        cfg.settings.remember_position = false;
        cfg.settings.subtitle_mode = SubtitleMode::Always;
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        let delay = |name| p.mpv_property(name).unwrap().parse::<f64>().unwrap();
        p.open(&sample(media, true)).unwrap();
        wait_for(20, "file loaded", || rec.loaded.lock().unwrap().len() == 1);
        assert_eq!(rec.loaded.lock().unwrap()[0].resume_position, None);
        assert_eq!(rec.loaded.lock().unwrap()[0].video_rotation, 90);
        assert_eq!(p.state().audio_track, Some(ita));
        assert_eq!(p.state().subtitle_track, None);
        assert_eq!(delay("sub-delay"), -0.25);
        assert_eq!(delay("audio-delay"), 0.125);
        assert_eq!(p.mpv_property("video-rotate").unwrap(), "90");
        p.set_rotation(0).unwrap();
        assert_eq!(p.file_preferences().rotation, None);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "different file loaded", || {
            rec.loaded.lock().unwrap().len() == 2
        });
        assert_eq!(delay("sub-delay"), 0.0);
        assert_eq!(delay("audio-delay"), 0.0);
        assert_eq!(p.mpv_property("video-rotate").unwrap(), "0");
        assert_eq!(
            ResumeStore::load(f.data.path())
                .preferences(&sample(media, true))
                .rotation,
            None
        );
        p.shutdown();
    });
}

#[test]
fn video_rotation_includes_the_files_own_rotation_metadata() {
    // Room for the load and the first frame (each may take up to 20 s on a busy machine).
    run_mpv(60, |dll| {
        let media = "rotated-90.mp4";
        if !sample_or_skip(media, true) {
            return;
        }
        let f = start(&dll, |c| c.settings.remember_position = false);
        let info = open_and_wait(&f, media);
        // The decoder reports the rotation from its first frame on, which can come after the load
        // event on a busy machine.
        wait_for(20, "first decoded frame", || {
            f.player.mpv_property("video-dec-params/rotate").is_ok()
        });
        let source = f.player.source_rotation().unwrap();
        assert!(matches!(source, 90 | 270), "source rotation {source}");
        assert_eq!(info.video_rotation, source);
        f.player.shutdown();
    });
}

#[test]
fn playback_settings_apply_at_startup_and_update_live() {
    run_mpv(30, |dll| {
        let f = start(&dll, |c| {
            c.settings.subtitle_scale = SubtitleSize::Large;
            c.settings.subtitle_background = true;
            c.settings.audio_device = Some("null/test-device".into());
            c.settings.clearer_dialogue = true;
            c.mpv_options
                .push(("af".into(), "@other:volume=0.5".into()));
        });
        let property = |name| f.player.mpv_property(name).unwrap();
        assert_eq!(property("sub-scale").parse::<f64>().unwrap(), 1.25);
        assert_eq!(property("sub-border-style"), "background-box");
        assert_eq!(property("sub-ass-override"), "scale");
        assert_eq!(property("audio-device"), "null/test-device");
        assert_eq!(property("audio-spdif"), "");
        assert!(property("af").contains("@other"));
        assert!(property("af").contains("@lanterna-dialogue"));

        f.player.update_settings(Settings::default()).unwrap();
        assert_eq!(property("sub-scale").parse::<f64>().unwrap(), 1.0);
        assert_eq!(property("sub-border-style"), "outline-and-shadow");
        assert_eq!(property("sub-ass-override"), "scale");
        assert_eq!(property("audio-device"), "auto");
        assert!(property("af").contains("@other"));
        assert!(!property("af").contains("@lanterna-dialogue"));

        f.player
            .update_settings(Settings {
                clearer_dialogue: true,
                ..Settings::default()
            })
            .unwrap();
        assert!(property("af").contains("@other"));
        assert!(property("af").contains("@lanterna-dialogue"));
        f.player
            .update_settings(Settings {
                clearer_dialogue: true,
                audio_passthrough: true,
                ..Settings::default()
            })
            .unwrap();
        assert_eq!(property("audio-spdif"), "ac3,eac3,dts,dts-hd,truehd");
        assert!(!property("af").contains("@lanterna-dialogue"));
        assert!(!f.player.state().audio_passthrough);
        f.player.update_settings(Settings::default()).unwrap();
        assert_eq!(property("audio-spdif"), "");
        f.player.shutdown();
    });
}

#[test]
fn clearer_dialogue_follows_the_audio_track_channel_count() {
    fn write_silent_wave(path: &Path, channels: u16) {
        let rate = 48_000_u32;
        let frame_bytes = channels * 2;
        let data_bytes = rate * u32::from(frame_bytes) * 5;
        let mut wave = b"RIFF".to_vec();
        wave.extend((36 + data_bytes).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16_u32.to_le_bytes()); // PCM format chunk size.
        wave.extend(1_u16.to_le_bytes()); // PCM format tag.
        wave.extend(channels.to_le_bytes());
        wave.extend(rate.to_le_bytes());
        wave.extend((rate * u32::from(frame_bytes)).to_le_bytes());
        wave.extend(frame_bytes.to_le_bytes());
        wave.extend(16_u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(data_bytes.to_le_bytes());
        wave.resize(44 + data_bytes as usize, 0);
        std::fs::write(path, wave).unwrap();
    }

    run_mpv(120, |dll| {
        let f = start(&dll, |c| {
            c.settings.clearer_dialogue = true;
            c.mpv_options
                .push(("audio-channels".into(), "stereo".into()));
            c.mpv_options.push(("ad-lavc-downmix".into(), "no".into()));
            c.mpv_options.push(("pause".into(), "yes".into()));
        });
        let surround = f.data.path().join("surround.wav");
        let stereo = f.data.path().join("stereo.wav");
        write_silent_wave(&surround, 6);
        write_silent_wave(&stereo, 2);
        f.player.open(&surround).unwrap();
        let has_downmix = || f.player.mpv_property("af").unwrap().contains("pan=stereo");
        wait_for(30, "surround audio downmix", has_downmix);
        let surround_id = f.player.state().audio_track.unwrap();
        f.player
            .mpv_command(&["audio-add", stereo.to_str().unwrap(), "select"])
            .unwrap();
        // The player is paused, so mpv only decodes (and reports the channel count of) a newly selected
        // audio track once it has been asked to seek: without the nudge the filter has nothing to
        // react to and the wait below depends on how fast mpv happens to get there.
        f.player
            .mpv_command(&["seek", "0", "absolute+exact"])
            .unwrap();
        wait_for(30, "stereo audio compressor", || {
            f.player
                .state()
                .audio_track
                .is_some_and(|id| id != surround_id)
                && !has_downmix()
        });
        f.player.select_audio(surround_id).unwrap();
        f.player
            .mpv_command(&["seek", "0", "absolute+exact"])
            .unwrap();
        wait_for(30, "surround downmix restored", has_downmix);
        f.player.shutdown();
    });
}

#[test]
fn subtitle_bottom_inset_sets_and_restores_the_position() {
    run_mpv(30, |dll| {
        let f = start(&dll, |_| {});
        f.player.set_subtitle_bottom_inset(Some(150), 1080).unwrap();
        assert_eq!(
            f.player
                .mpv_property("sub-pos")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            89.0
        );
        f.player.set_subtitle_bottom_inset(None, 1080).unwrap();
        assert_eq!(
            f.player
                .mpv_property("sub-pos")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            100.0
        );
    });
}

#[test]
fn subtitle_visibility_leaves_the_track_selected_and_resets_on_load() {
    run_mpv(20, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Always);
        open_and_wait(&f, "multi-audio-subs.mkv");
        let track = f.player.mpv_property("sid").unwrap();
        assert_ne!(track, "no");
        let prefs = f.player.file_preferences();
        let visibility = || f.player.mpv_property("sub-visibility").unwrap();
        f.player.set_subtitle_visibility(false).unwrap();
        assert_eq!(visibility(), "no");
        assert_eq!(f.player.mpv_property("sid").unwrap(), track);
        f.player.set_subtitle_visibility(true).unwrap();
        assert_eq!(visibility(), "yes");
        assert_eq!(f.player.file_preferences(), prefs);

        f.player.set_subtitle_visibility(false).unwrap();
        open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(visibility(), "yes");
    });
}

#[test]
fn external_subtitle_can_be_added() {
    run_mpv(60, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        open_and_wait(&f, "h264-1080p.mp4");
        assert!(f.player.state().subtitle_track.is_none());
        f.player
            .add_subtitle_file(&sample("subs.ass", true))
            .unwrap();
        wait_for(10, "external subtitle selected", || {
            f.player.state().subtitle_track.is_some()
        });
        f.player.shutdown();
    });
}

#[test]
fn embedded_cover_stays_unselected_during_audio_playback() {
    let name = "audio/cover-embedded.mp3";
    if !sample_or_skip(name, true) {
        return;
    }
    run_mpv(30, move |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, name);
        assert_eq!(info.kind, MediaKind::Audio);
        assert_eq!(info.title.as_deref(), Some("Test Tone"));
        assert_eq!(info.artist.as_deref(), Some("Lanterna"));
        assert_eq!(info.album.as_deref(), Some("Samples"));
        assert_eq!((info.video_width, info.video_height), (0, 0));
        assert!(
            info.tracks
                .iter()
                .any(|t| t.kind == TrackKind::Video && t.albumart)
        );
        wait_for(5, "audio playback", || f.player.state().position > 0.1);
        assert_eq!(f.player.mpv_property("vid").unwrap(), "no");
        assert!(f.player.mpv_property("current-vo").is_err());
        f.player.shutdown();
    });
}

#[test]
fn short_audio_saves_no_position_but_an_audiobook_resumes() {
    let short = "audio/no-cover.opus";
    let long = "audio/audiobook.m4b";
    if !sample_or_skip(short, true) || !sample_or_skip(long, true) {
        return;
    }
    run_mpv(60, move |dll| {
        let f = start(&dll, |cfg| {
            cfg.resume_rules.min_position = 0.5;
            cfg.resume_rules.end_margin = 0.5;
            cfg.mpv_options.push(("pause".into(), "yes".into()));
        });
        assert_eq!(open_and_wait(&f, short).kind, MediaKind::Audio);
        f.player.seek_absolute(2.0).unwrap();
        wait_for(5, "seek in short audio", || {
            (1.5..2.5).contains(&f.player.state().position)
        });
        assert_eq!(open_and_wait(&f, short).resume_position, None);
        assert!(ResumeStore::load(f.data.path()).is_empty());

        let info = open_and_wait(&f, long);
        assert_eq!(info.kind, MediaKind::Audio);
        assert!((1499.0..1501.0).contains(&info.duration));
        f.player.seek_absolute(600.0).unwrap();
        wait_for(10, "audiobook position saved", || {
            (599.0..601.0).contains(&f.player.state().position)
                && ResumeStore::load(f.data.path()).len() == 1
        });
        let info = open_and_wait(&f, long);
        assert!(
            info.resume_position
                .is_some_and(|p| (599.0..601.0).contains(&p))
        );
        wait_for(5, "audiobook playback starts at the saved position", || {
            f.player
                .mpv_property("time-pos")
                .ok()
                .and_then(|p| p.parse::<f64>().ok())
                .is_some_and(|p| (599.0..601.0).contains(&p))
        });
        f.player.shutdown();
        assert_eq!(ResumeStore::load(f.data.path()).len(), 1);
    });
}

#[test]
fn cover_art_prefers_embedded_then_folder_and_ignores_video() {
    let embedded = "audio/cover-embedded.mp3";
    let folder = "audio/flac-folder/track.flac";
    let no_cover = "audio/no-cover.opus";
    let video = "h264-1080p.mp4";
    if ![embedded, folder, no_cover, video]
        .into_iter()
        .all(|n| sample_or_skip(n, true))
    {
        return;
    }
    run_mpv(60, move |dll| {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let generator = ThumbnailGenerator::new(MpvLib::load(&dll).unwrap(), &cache).unwrap();
        let mp3 = dir.path().join("track.mp3");
        let flac = dir.path().join("track.flac");
        let video_copy = dir.path().join("video.mka");
        let cover = dir.path().join("FrOnT.JpEg");
        std::fs::copy(sample(embedded, true), &mp3).unwrap();
        std::fs::copy(sample(folder, true), &flac).unwrap();
        std::fs::copy(sample(video, true), &video_copy).unwrap();
        std::fs::copy(sample("audio/flac-folder/cover.jpg", true), &cover).unwrap();

        let art = generator.cover_art(&mp3).unwrap().unwrap();
        assert!(art.starts_with(&cache));
        assert!(std::fs::read(&art).unwrap().starts_with(&[0xff, 0xd8]));
        assert_eq!(generator.cover_art(&mp3).unwrap(), Some(art));
        assert_eq!(
            generator.cover_art(&sample(folder, true)).unwrap(),
            Some(sample("audio/flac-folder/cover.jpg", true))
        );
        assert_eq!(generator.cover_art(&flac).unwrap(), Some(cover));
        assert_eq!(generator.cover_art(&sample(no_cover, true)).unwrap(), None);
        assert_eq!(generator.cover_art(&video_copy).unwrap(), None);
        assert!(generator.thumbnail_at(&video_copy, 0.0).unwrap().is_file());
    });
}

#[test]
fn update_settings_reapplies_subtitle_choice_on_current_file() {
    run_mpv(120, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let sub = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle)
            .unwrap()
            .id;
        let ita = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita"))
            .unwrap()
            .id;
        // English audio, Italian wanted, auto: subtitle on.
        wait_for(10, "ita sub on", || {
            f.player.state().subtitle_track == Some(sub)
        });

        f.player
            .update_settings(settings_of(&f, |s| s.subtitle_mode = SubtitleMode::Off))
            .unwrap();
        wait_for(10, "sub off", || f.player.state().subtitle_track.is_none());
        f.player
            .update_settings(settings_of(&f, |s| s.subtitle_mode = SubtitleMode::Always))
            .unwrap();
        wait_for(10, "sub on again", || {
            f.player.state().subtitle_track == Some(sub)
        });

        // A manually chosen audio track is kept, and the choice follows it: Italian audio, auto -> no subtitle.
        f.player.select_audio(ita).unwrap();
        wait_for(10, "ita audio", || {
            f.player.state().audio_track == Some(ita)
        });
        f.player
            .update_settings(settings_of(&f, |s| s.subtitle_mode = SubtitleMode::Auto))
            .unwrap();
        wait_for(10, "no sub for ita audio", || {
            f.player.state().subtitle_track.is_none()
        });
        assert_eq!(f.player.state().audio_track, Some(ita));

        // hwdec is switched live and playback goes on.
        f.player
            .update_settings(settings_of(&f, |s| s.hardware_decoding = false))
            .unwrap();
        let before = f.player.state().position;
        wait_for(10, "still playing", || {
            f.player.state().position > before + 0.3
        });
        f.player
            .update_settings(settings_of(&f, |s| s.hardware_decoding = true))
            .unwrap();

        // The new preferences apply to the next file.
        f.player
            .update_settings(settings_of(&f, |s| s.audio_languages = vec!["it".into()]))
            .unwrap();
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let ita = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita"))
            .unwrap()
            .id;
        wait_for(10, "next file uses the new audio language", || {
            f.player.state().audio_track == Some(ita)
        });
        f.player.shutdown();
        assert!(matches!(
            f.player.update_settings(Settings::default()),
            Err(CoreError::Shutdown)
        ));
    });
}

#[test]
fn update_settings_remember_position_applies_immediately() {
    run_mpv(90, |dll| {
        let data = tempfile::tempdir().unwrap();
        let (p, rec) = start_player(resume_config(&dll, data.path(), TEST_RESUME_RULES));
        let s = Settings {
            remember_position: false,
            ..Settings::default()
        };
        p.update_settings(s).unwrap();
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            ResumeStore::load(data.path()).is_empty(),
            "saved although remember_position is off"
        );
        // Turning it on is effective at once: the next pause saves.
        p.update_settings(Settings::default()).unwrap();
        p.set_paused(false).unwrap();
        wait_for(10, "unpaused", || !p.state().paused);
        p.set_paused(true).unwrap();
        wait_for(10, "position stored", || {
            ResumeStore::load(data.path()).len() == 1
        });
        p.shutdown();
    });
}

#[test]
fn external_subtitle_replacement_keeps_the_selection_rules() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| {
            let p = dir.path().join(name);
            std::fs::copy(sample("subs.ass", true), &p).unwrap();
            p.to_string_lossy().into_owned()
        };
        let (a, b, c) = (path("a.ass"), path("b.ass"), path("c.ass"));
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        open_and_wait(&f, "h264-1080p.mp4");
        assert!(f.player.external_subtitle_tracks(&a).is_empty());
        // Nothing selected and not asked to select: the new track stays unselected.
        let first = f
            .player
            .replace_external_subtitle(&[], &a, "A", false)
            .unwrap()
            .expect("track id");
        assert_eq!(f.player.external_subtitle_tracks(&a), vec![(first, false)]);
        assert_eq!(f.player.state().subtitle_track, None);
        // Asked to select: it is selected.
        f.player
            .replace_external_subtitle(&[], &b, "B", true)
            .unwrap()
            .expect("track id");
        wait_for(10, "B selected", || {
            f.player.external_subtitle_tracks(&b).iter().any(|t| t.1)
        });
        // Replacing the selected B: its replacement is selected, B is gone.
        let replaced = f
            .player
            .replace_external_subtitle(std::slice::from_ref(&b), &c, "C", false)
            .unwrap()
            .expect("track id");
        assert!(f.player.external_subtitle_tracks(&b).is_empty());
        assert_eq!(
            f.player.external_subtitle_tracks(&c),
            vec![(replaced, true)]
        );
        f.player.shutdown();
    });
}

/// A host that draws the subtitles of a 360 video keeps doing so whatever else shows or hides them.
#[test]
fn subtitles_drawn_by_the_host_are_not_drawn_by_mpv_too() {
    run_mpv(60, |dll| {
        let media = "multi-audio-subs.mkv";
        if !sample_or_skip(media, true) || !sample_or_skip("h264-1080p.mp4", true) {
            return;
        }
        let f = start(&dll, |config| {
            config.settings.subtitle_mode = SubtitleMode::Always;
        });
        open_and_wait(&f, media);
        let player = &f.player;
        let drawn = || {
            ["sub-visibility", "secondary-sub-visibility"]
                .map(|name| player.mpv_property(name).unwrap() == "yes")
        };
        assert_eq!(drawn(), [true, true]);
        player.set_subtitles_on_host(true).unwrap();
        assert_eq!(drawn(), [false, false]);

        let extra = f.data.path().join("second.srt");
        std::fs::write(&extra, "1\n00:00:00,000 --> 00:00:19,000\nSecondary\n").unwrap();
        let second = player
            .replace_external_subtitle(&[], extra.to_str().unwrap(), "Second", false)
            .unwrap()
            .unwrap();
        player.select_secondary_subtitle(Some(second)).unwrap();
        player.set_secondary_subtitle_position(72).unwrap();
        assert_eq!(drawn(), [false, false], "a second track was chosen");
        wait_for(10, "both texts", || {
            let text = player.host_subtitles().unwrap();
            !text.primary.is_empty() && text.secondary == "Secondary"
        });
        assert_eq!(player.host_subtitles().unwrap().secondary_position, 72);

        // A translation hides the original and shows it again.
        player.set_subtitle_visibility(false).unwrap();
        let text = player.host_subtitles().unwrap();
        assert_eq!(
            (text.primary.as_str(), text.secondary.as_str()),
            ("", "Secondary")
        );
        player.set_subtitle_visibility(true).unwrap();
        assert_eq!(drawn(), [false, false], "the translation is over");

        open_and_wait(&f, "h264-1080p.mp4");
        open_and_wait(&f, media);
        assert_eq!(drawn(), [false, false], "another file was opened");
        player.set_subtitles_on_host(false).unwrap();
        assert_eq!(drawn(), [true, true]);
        player.shutdown();
    });
}

#[test]
fn secondary_subtitle_restores_the_external_track_and_its_timing() {
    run_mpv(90, |dll| {
        let media = "multi-audio-subs.mkv";
        if !sample_or_skip(media, true) || !sample_or_skip("h264-1080p.mp4", true) {
            return;
        }
        let f = start(&dll, |config| {
            config.settings.subtitle_mode = SubtitleMode::Always;
            config.settings.remember_position = false;
        });
        let info = open_and_wait(&f, media);
        let primary = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle)
            .unwrap()
            .id;
        let a = f.data.path().join("first.srt");
        let b = f.data.path().join("replacement.srt");
        for path in [&a, &b] {
            std::fs::write(path, "1\n00:00:00,000 --> 00:00:19,000\nSecondary\n").unwrap();
        }
        let player = &f.player;
        let a = a.to_str().unwrap();
        let b = b.to_str().unwrap();
        let second = player
            .replace_external_subtitle(&[], a, "Second", false)
            .unwrap()
            .unwrap();
        player.select_secondary_subtitle(Some(second)).unwrap();
        player.set_secondary_subtitle_delay(-0.2).unwrap();
        player.set_secondary_subtitle_position(72).unwrap();
        player.set_subtitle_bottom_inset(Some(100), 500).unwrap();
        assert_eq!(
            player
                .mpv_property("sub-delay")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            0.0
        );
        assert_eq!(
            player
                .mpv_property("secondary-sub-delay")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            -0.2
        );
        let position = |name| player.mpv_property(name).unwrap().parse::<f64>().unwrap();
        assert_eq!(position("sub-pos") - position("secondary-sub-pos"), 28.0);
        let replacement = player
            .replace_external_subtitle(&[a.into()], b, "Updated", false)
            .unwrap()
            .unwrap();
        wait_for(5, "replacement secondary", || {
            player.state().secondary_subtitle_track == Some(replacement)
        });
        assert_eq!(player.state().subtitle_track, Some(primary));

        open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(player.state().secondary_subtitle_track, None);
        assert_eq!(player.subtitle_preferences().secondary_delay, None);
        open_and_wait(&f, media);
        let ids = player.external_subtitle_tracks(b);
        assert_eq!(ids.len(), 1);
        wait_for(5, "remembered secondary", || {
            player.state().secondary_subtitle_track == Some(ids[0].0)
        });
        assert_eq!(player.state().subtitle_track, Some(primary));
        assert_eq!(player.subtitle_preferences().secondary_delay, Some(-0.2));
        assert_eq!(player.subtitle_preferences().secondary_position, Some(72));
        player.shutdown();
    });
}

#[test]
#[cfg(feature = "subtitle-sync")]
fn subtitle_sync_recovers_a_shifted_speech_sample_and_undoes_after_reopen() {
    use std::sync::atomic::AtomicBool;

    use lanterna_core::media::tracks::sync::Progress;
    use lanterna_core::speech::srt;

    run_mpv(90, |dll| {
        let media = "subtitle-sync.mov";
        if !sample(media, true).is_file() || !sample("subtitle-sync.srt", true).is_file() {
            eprintln!("SKIPPED: speech fixture missing (run tools/make-subtitle-sync-sample.py)");
            return;
        }
        let ffmpeg = std::env::var_os("LANTERNA_TEST_FFMPEG").map_or_else(
            || {
                if cfg!(windows) {
                    dll.with_file_name("ffmpeg.exe")
                } else {
                    "ffmpeg".into()
                }
            },
            std::path::PathBuf::from,
        );
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, media);
        let truth = std::fs::read_to_string(sample("subtitle-sync.srt", true)).unwrap();
        let mut shifted = srt::parse(&truth);
        for cue in &mut shifted {
            cue.start += 2.0;
            cue.end += 2.0;
        }
        let input = f.data.path().join("late.srt");
        let original = srt::write(&shifted);
        std::fs::write(&input, &original).unwrap();
        let player = &f.player;
        player.add_subtitle_file(&input).unwrap();
        player.set_subtitle_delay(0.25).unwrap();
        let cache = f.data.path().join("sync");
        let stop = Arc::new(AtomicBool::new(false));
        let progress: Progress = Arc::new(|_| {});
        let request = player
            .prepare_subtitle_sync(&info.path, cache.clone())
            .unwrap()
            .unwrap();
        let synced = request.run(&ffmpeg, &stop, &progress).unwrap();
        assert!(
            (synced.correction.shift_ms + 2000).abs() <= 400,
            "{:?}",
            synced.correction
        );
        let hit = request
            .run(Path::new("unused-ffmpeg-for-cache-hit"), &stop, &progress)
            .unwrap();
        assert_eq!(hit.correction, synced.correction);
        open_and_wait(&f, media);
        player.add_subtitle_file(&input).unwrap();
        assert!(
            !player
                .apply_subtitle_sync(&request, synced.clone(), "Stale".into(), &stop)
                .unwrap()
        );
        player.set_subtitle_delay(0.25).unwrap();
        let request = player
            .prepare_subtitle_sync(&info.path, cache.clone())
            .unwrap()
            .unwrap();
        assert!(
            player
                .apply_subtitle_sync(&request, synced, "Synchronized".into(), &stop)
                .unwrap()
        );
        assert!(player.subtitle_preferences().can_undo_sync());
        assert_eq!(player.file_preferences().sub_delay, None);
        assert_eq!(std::fs::read_to_string(&input).unwrap(), original);
        let files = std::fs::read_dir(cache)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension()?.to_str()? == "srt").then_some(path)
            })
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 1);
        player.shutdown();
        let config = PlayerConfig::new(dll, f.data.path().to_path_buf());
        let (reopened, rec) = start_player(config);
        reopened.open(&sample(media, true)).unwrap();
        wait_for(5, "file reopened after player shutdown", || {
            !rec.loaded.lock().unwrap().is_empty()
        });
        let player = &reopened;
        wait_for(5, "synchronized track restored", || {
            player
                .external_subtitle_tracks(files[0].to_str().unwrap())
                .iter()
                .any(|t| t.1)
        });
        let alternative = f.data.path().join("generated.srt");
        std::fs::write(&alternative, &truth).unwrap();
        let alternative = alternative.to_str().unwrap();
        let id = player
            .replace_external_subtitle(&[], alternative, "Generated", false)
            .unwrap()
            .unwrap();
        player.select_secondary_subtitle(Some(id)).unwrap();
        player.select_subtitle(Some(id)).unwrap();
        player
            .replace_external_subtitle(&[], files[0].to_str().unwrap(), "Synchronized", true)
            .unwrap();
        player
            .replace_external_subtitle(&[alternative.into()], alternative, "Generated", true)
            .unwrap();
        player.open(&sample(media, true)).unwrap();
        wait_for(5, "generated track remains primary after reopening", || {
            rec.loaded.lock().unwrap().len() == 2
                && player
                    .external_subtitle_tracks(alternative)
                    .iter()
                    .any(|t| t.1)
        });
        assert_eq!(player.state().secondary_subtitle_track, None);
        assert!(player.undo_subtitle_sync().unwrap());
        assert_eq!(player.file_preferences().sub_delay, Some(0.25));
        assert!(!player.subtitle_preferences().can_undo_sync());
        assert!(
            player
                .external_subtitle_tracks(input.to_str().unwrap())
                .iter()
                .any(|t| t.1)
        );
        player.open(&sample(media, true)).unwrap();
        wait_for(5, "original subtitle restored after reopening", || {
            rec.loaded.lock().unwrap().len() == 3
        });
        assert!(
            player
                .external_subtitle_tracks(input.to_str().unwrap())
                .iter()
                .any(|t| t.1)
        );
        player.shutdown();
    });
}

#[test]
#[cfg(all(windows, feature = "subtitle-sync"))]
#[ignore = "requires the original films and subtitle fixtures"]
fn subtitle_sync_nas_films() {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    use lanterna_core::media::tracks::sync::Progress;
    use lanterna_core::speech::{lang, srt};

    let movies = std::env::var_os("LANTERNA_SYNC_MOVIES")
        .map_or_else(|| PathBuf::from("Z:/Jellyfin/Movies"), PathBuf::from);
    assert!(
        movies.is_dir(),
        "NAS films are unavailable at {}",
        movies.display()
    );
    let subtitles =
        PathBuf::from(std::env::var_os("LANTERNA_SYNC_SUBTITLES").expect(
            "set LANTERNA_SYNC_SUBTITLES to the folder containing 21_en.srt and 300_en.srt",
        ));
    run_mpv(1800, move |dll| {
        let ffmpeg = std::env::var_os("LANTERNA_TEST_FFMPEG")
            .map_or_else(|| dll.with_file_name("ffmpeg.exe"), PathBuf::from);
        let f = start(&dll, |_| {});
        let player = &f.player;
        let progress: Progress = Arc::new(|_| {});
        let stop = Arc::new(AtomicBool::new(false));
        let pal = 25.0 / (24_000.0 / 1001.0);
        for (i, (film, year)) in [("300", 2007), ("21", 2008)].into_iter().enumerate() {
            let media = std::fs::read_dir(movies.join(format!("{film} ({year})")))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| {
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mkv"))
                })
                .expect("film MKV");
            let truth = srt::parse(
                &std::fs::read_to_string(subtitles.join(format!("{film}_en.srt"))).unwrap(),
            );
            player.open(&media).unwrap();
            wait_for(30, "NAS film loaded", || {
                f.rec.loaded.lock().unwrap().len() == i + 1
            });
            let info = f.rec.loaded.lock().unwrap()[i].clone();
            player.set_paused(true).unwrap();
            for language in if film == "300" {
                &["en", "it"][..]
            } else {
                &["en"][..]
            } {
                let audio = info
                    .tracks
                    .iter()
                    .find(|t| {
                        t.kind == TrackKind::Audio
                            && t.lang
                                .as_deref()
                                .is_some_and(|code| lang::is_same_language(code, language))
                    })
                    .expect("requested audio track");
                player.select_audio(audio.id).unwrap();
                for (variant, rate, shift) in [
                    ("original", 1.0, 0.0),
                    ("+4s", 1.0, 4.0),
                    ("-7s", 1.0, -7.0),
                    ("PAL faster", pal, 0.0),
                    ("PAL slower", 1.0 / pal, 0.0),
                ] {
                    if *language == "it" && variant != "+4s" {
                        continue;
                    }
                    let cues: Vec<_> = truth
                        .iter()
                        .map(|c| {
                            srt::Cue::new(c.start * rate + shift, c.end * rate + shift, &c.text)
                        })
                        .collect();
                    let input = f
                        .data
                        .path()
                        .join(format!("{film}-{language}-{variant}.srt"));
                    std::fs::write(&input, srt::write(&cues)).unwrap();
                    player.add_subtitle_file(&input).unwrap();
                    let output = f
                        .data
                        .path()
                        .join("sync")
                        .join(format!("{film}-{language}-{variant}"));
                    let req = player
                        .prepare_subtitle_sync(&info.path, output.clone())
                        .unwrap()
                        .unwrap();
                    let start = Instant::now();
                    let result = req.run(&ffmpeg, &stop, &progress);
                    println!(
                        "{film} {language} aid={} {variant}: {:?}, {:.2}s",
                        audio.id,
                        result.as_ref().map(|r| r.correction),
                        start.elapsed().as_secs_f64()
                    );
                    let synced = result.expect("real-film synchronization");
                    assert!((synced.correction.ratio * rate - 1.0).abs() < 0.0015);
                    let srt_file = std::fs::read_dir(output)
                        .unwrap()
                        .map(|entry| entry.unwrap().path())
                        .find(|path| path.extension().is_some_and(|ext| ext == "srt"))
                        .unwrap();
                    let fixed = srt::parse(&std::fs::read_to_string(srt_file).unwrap());
                    assert_eq!(fixed.len(), truth.len());
                    let mut errors: Vec<_> = fixed
                        .iter()
                        .zip(&truth)
                        .map(|(a, b)| (a.start - b.start).abs())
                        .collect();
                    errors.sort_unstable_by(f64::total_cmp);
                    println!("  median absolute error {:.3}s", errors[errors.len() / 2]);
                    assert!(errors[errors.len() / 2] < 0.5);
                }
            }
        }
        player.shutdown();
    });
}

#[test]
#[cfg(all(windows, feature = "subtitle-sync"))]
fn subtitle_sync_reports_progress_during_embedded_extraction() {
    use lanterna_core::media::tracks::sync::Progress;
    use std::sync::{Mutex, atomic::AtomicBool};

    run_mpv(30, |dll| {
        let media = "multi-audio-subs.mkv";
        if !sample_or_skip(media, true) {
            return;
        }
        let f = start(&dll, |config| {
            config.settings.subtitle_mode = SubtitleMode::Always
        });
        let info = open_and_wait(&f, media);
        let reported = Arc::new(Mutex::new(Vec::new()));
        let progress: Progress = Arc::new({
            let reported = Arc::clone(&reported);
            move |value| reported.lock().unwrap().push(value)
        });
        let request = f
            .player
            .prepare_subtitle_sync(&info.path, f.data.path().join("sync"))
            .unwrap()
            .expect("embedded subtitle request");
        let result = request.run(
            &dll.with_file_name("ffmpeg.exe"),
            &Arc::new(AtomicBool::new(false)),
            &progress,
        );
        assert!(
            reported
                .lock()
                .unwrap()
                .iter()
                .any(|&percent| (1..20).contains(&percent)),
            "{result:?}"
        );
        f.player.shutdown();
    });
}

#[test]
fn track_list_refresh_after_external_subtitle() {
    run_mpv(90, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!(info.tracks.iter().all(|t| t.kind != TrackKind::Subtitle));
        f.player
            .add_subtitle_file(&sample("subs.ass", true))
            .unwrap();
        wait_for(10, "tracks changed", || {
            f.rec.tracks_changed.lock().unwrap().iter().any(|l| {
                l.iter()
                    .any(|t| t.kind == TrackKind::Subtitle && t.external)
            })
        });
        let list = f
            .rec
            .tracks_changed
            .lock()
            .unwrap()
            .iter()
            .find(|l| l.iter().any(|t| t.external))
            .unwrap()
            .clone();
        let ext = list.iter().find(|t| t.external).unwrap();
        wait_for(10, "the new track is selected", || {
            f.player.state().subtitle_track == Some(ext.id)
        });
        // The notification came after the load one.
        let log = f.rec.log.lock().unwrap().clone();
        let loaded = log.iter().position(|(_, e)| *e == Ev::Loaded).unwrap();
        let changed = log
            .iter()
            .position(|(_, e)| *e == Ev::TracksChanged)
            .unwrap();
        assert!(loaded < changed, "{log:?}");
        f.player.shutdown();
    });
}

#[test]
fn sidecar_subtitle_is_visible_to_the_track_choice() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(sample("h264-1080p.mp4", true), dir.path().join("movie.mp4")).unwrap();
        std::fs::copy(sample("subs.ass", true), dir.path().join("movie.ass")).unwrap();
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Always);
        f.player.open(&dir.path().join("movie.mp4")).unwrap();
        wait_for(20, "loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        let ext = info
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.external)
            .expect("sidecar in MediaInfo")
            .id;
        wait_for(10, "sidecar selected", || {
            f.player.state().subtitle_track == Some(ext)
        });
        f.player.shutdown();
    });
}
