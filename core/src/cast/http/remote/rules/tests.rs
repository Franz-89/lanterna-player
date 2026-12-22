use super::*;
use crate::media::profile::MediaProfile;

fn track(id: i64) -> RemoteTrack {
    RemoteTrack {
        id,
        label: format!("track {id}"),
    }
}

/// A video playing here, loaded, with two audio tracks and one subtitle track.
fn video() -> RemoteInput {
    RemoteInput {
        title: "Film".into(),
        has_media: true,
        profile: MediaProfile::for_kind(crate::MediaKind::Video),
        playback: PlaybackState {
            position: 12.0,
            duration: 100.0,
            volume: 80.0,
            speed: 1.0,
            audio_track: Some(1),
            ..PlaybackState::default()
        },
        can_previous: true,
        can_next: true,
        audio: vec![track(1), track(2)],
        subtitles: vec![track(5)],
        skip: SkipShown::Offer(ChapterKind::Intro),
        ..RemoteInput::default()
    }
}

fn picture() -> RemoteInput {
    RemoteInput {
        profile: MediaProfile::for_kind(crate::MediaKind::Image),
        audio: vec![],
        subtitles: vec![],
        skip: SkipShown::Hidden,
        ..video()
    }
}

fn tv() -> TvView {
    TvView {
        position: 40.0,
        duration: Some(90.0),
        paused: true,
        volume: 30.0,
        muted: true,
    }
}

const EVERY_COMMAND: [RemoteCommand; 14] = [
    RemoteCommand::PlayPause,
    RemoteCommand::SeekRelative(10.0),
    RemoteCommand::SeekTo(50.0),
    RemoteCommand::Volume(50.0),
    RemoteCommand::Mute,
    RemoteCommand::Previous,
    RemoteCommand::Next,
    RemoteCommand::CycleAudio,
    RemoteCommand::CycleSubtitle,
    RemoteCommand::Audio(2),
    RemoteCommand::Subtitle(Some(5)),
    RemoteCommand::Speed(1.5),
    RemoteCommand::Fullscreen,
    RemoteCommand::Skip,
];

#[test]
fn a_video_playing_here_lets_every_command_through() {
    let input = video();
    for command in EVERY_COMMAND {
        assert_eq!(input.allow(command, true), Some(command), "{command:?}");
    }
    assert_eq!(
        input.allow(RemoteCommand::Subtitle(None), true),
        Some(RemoteCommand::Subtitle(None))
    );
}

#[test]
fn a_command_made_for_an_earlier_file_is_dropped() {
    let input = video();
    for command in EVERY_COMMAND {
        assert_eq!(input.allow(command, false), None, "{command:?}");
    }
}

#[test]
fn nothing_acts_while_a_file_loads_or_none_is_open() {
    for input in [
        RemoteInput {
            loading: true,
            ..video()
        },
        RemoteInput {
            has_media: false,
            ..video()
        },
    ] {
        for command in EVERY_COMMAND {
            assert_eq!(input.allow(command, true), None, "{command:?}");
        }
    }
}

#[test]
fn behind_a_dialog_only_transport_and_sound_act() {
    let input = RemoteInput {
        dialog_open: true,
        ..video()
    };
    let allowed = [
        RemoteCommand::PlayPause,
        RemoteCommand::SeekRelative(10.0),
        RemoteCommand::SeekTo(50.0),
        RemoteCommand::Volume(50.0),
        RemoteCommand::Mute,
    ];
    for command in EVERY_COMMAND {
        let expected = allowed.contains(&command).then_some(command);
        assert_eq!(input.allow(command, true), expected, "{command:?}");
    }
}

#[test]
fn seek_to_needs_a_timeline_and_stays_inside_a_known_length() {
    let input = video();
    assert_eq!(
        input.allow(RemoteCommand::SeekTo(500.0), true),
        Some(RemoteCommand::SeekTo(100.0))
    );
    assert_eq!(
        input.allow(RemoteCommand::SeekTo(5.0), true),
        Some(RemoteCommand::SeekTo(5.0))
    );
    assert_eq!(picture().allow(RemoteCommand::SeekTo(5.0), true), None);
    let unknown_length = RemoteInput {
        playback: PlaybackState {
            duration: 0.0,
            ..video().playback
        },
        ..video()
    };
    assert_eq!(
        unknown_length.allow(RemoteCommand::SeekTo(5.0), true),
        Some(RemoteCommand::SeekTo(5.0))
    );
}

#[test]
fn seek_to_follows_the_length_the_tv_reports() {
    let input = RemoteInput {
        tv: Some(tv()),
        casting: true,
        ..video()
    };
    assert_eq!(
        input.allow(RemoteCommand::SeekTo(95.0), true),
        Some(RemoteCommand::SeekTo(90.0))
    );
}

#[test]
fn volume_needs_sound_and_stays_inside_the_range() {
    assert_eq!(
        video().allow(RemoteCommand::Volume(129.6), true),
        Some(RemoteCommand::Volume(130.0))
    );
    assert_eq!(
        video().allow(RemoteCommand::Volume(40.4), true),
        Some(RemoteCommand::Volume(40.0))
    );
    let casting = RemoteInput {
        casting: true,
        tv: Some(tv()),
        ..video()
    };
    assert_eq!(
        casting.allow(RemoteCommand::Volume(120.0), true),
        Some(RemoteCommand::Volume(100.0))
    );
    assert_eq!(picture().allow(RemoteCommand::Volume(50.0), true), None);
}

#[test]
fn only_offered_tracks_can_be_picked() {
    let input = video();
    assert_eq!(input.allow(RemoteCommand::Audio(3), true), None);
    assert_eq!(input.allow(RemoteCommand::Subtitle(Some(1)), true), None);
    assert_eq!(
        input.allow(RemoteCommand::Subtitle(Some(5)), true),
        Some(RemoteCommand::Subtitle(Some(5)))
    );
    let silent = RemoteInput {
        profile: MediaProfile {
            volume: false,
            ..video().profile
        },
        ..video()
    };
    assert_eq!(silent.allow(RemoteCommand::Audio(2), true), None);
    let no_subtitles = RemoteInput {
        profile: MediaProfile {
            subtitles: false,
            ..video().profile
        },
        ..video()
    };
    assert_eq!(
        no_subtitles.allow(RemoteCommand::Subtitle(None), true),
        None
    );
    assert_eq!(
        no_subtitles.allow(RemoteCommand::Subtitle(Some(5)), true),
        None
    );
}

#[test]
fn speed_needs_a_player_here() {
    let casting = RemoteInput {
        casting: true,
        ..video()
    };
    assert_eq!(casting.allow(RemoteCommand::Speed(1.5), true), None);
    assert_eq!(picture().allow(RemoteCommand::Speed(1.5), true), None);
}

#[test]
fn fullscreen_needs_a_picture_to_show() {
    let audio = RemoteInput {
        profile: MediaProfile::for_kind(crate::MediaKind::Audio),
        ..video()
    };
    assert_eq!(audio.allow(RemoteCommand::Fullscreen, true), None);
}

#[test]
fn skip_needs_a_prompt_and_no_tv() {
    let none = RemoteInput {
        skip: SkipShown::Hidden,
        ..video()
    };
    assert_eq!(none.allow(RemoteCommand::Skip, true), None);
    let casting = RemoteInput {
        casting: true,
        ..video()
    };
    assert_eq!(casting.allow(RemoteCommand::Skip, true), None);
    let undo = RemoteInput {
        skip: SkipShown::Undo(ChapterKind::Credits),
        ..video()
    };
    assert_eq!(
        undo.allow(RemoteCommand::Skip, true),
        Some(RemoteCommand::Skip)
    );
}

#[test]
fn the_skip_button_follows_the_prompt() {
    assert_eq!(RemoteSkip::of(SkipShown::Hidden), None);
    assert_eq!(
        RemoteSkip::of(SkipShown::Undo(ChapterKind::Intro)),
        Some(RemoteSkip::Undo)
    );
    for (kind, skip) in [
        (ChapterKind::Intro, RemoteSkip::Intro),
        (ChapterKind::Recap, RemoteSkip::Recap),
        (ChapterKind::Credits, RemoteSkip::Credits),
        (ChapterKind::Preview, RemoteSkip::Preview),
    ] {
        assert_eq!(RemoteSkip::of(SkipShown::Offer(kind)), Some(skip));
    }
}

#[test]
fn the_state_of_a_video_playing_here() {
    let state = video().state();
    assert!(state.media && state.can_seek);
    assert_eq!(state.title, "Film");
    assert_eq!((state.position, state.duration), (12.0, 100.0));
    assert_eq!((state.volume, state.volume_max), (80.0, crate::VOLUME_MAX));
    assert!(state.volume_enabled && state.speed_enabled && state.can_fullscreen);
    assert!(state.previous && state.next);
    assert_eq!(state.audio.len(), 2);
    assert_eq!(state.subtitles.len(), 1);
    assert_eq!(state.audio_id, Some(1));
    assert_eq!(state.skip, Some(RemoteSkip::Intro));
}

#[test]
fn the_state_of_a_picture_has_no_time_sound_or_speed() {
    let mut input = picture();
    input.playback.paused = false;
    let state = input.state();
    assert!(state.media && !state.can_seek);
    assert_eq!((state.position, state.duration), (0.0, 0.0));
    assert!(state.paused);
    assert!(!state.volume_enabled && !state.speed_enabled);
    assert!(state.audio.is_empty() && state.subtitles.is_empty());
}

#[test]
fn the_state_follows_the_tv_while_casting() {
    let state = RemoteInput {
        tv: Some(tv()),
        casting: true,
        ..video()
    }
    .state();
    assert_eq!((state.position, state.duration), (40.0, 90.0));
    assert!(state.paused && state.muted);
    assert_eq!((state.volume, state.volume_max), (30.0, 100.0));
    assert!(!state.speed_enabled);
    assert_eq!(state.skip, None);
}

#[test]
fn the_state_keeps_the_files_length_when_the_tv_does_not_know_it() {
    let state = RemoteInput {
        tv: Some(TvView {
            duration: None,
            ..tv()
        }),
        casting: true,
        ..video()
    }
    .state();
    assert_eq!(state.duration, 100.0);
}

#[test]
fn a_passthrough_output_has_no_volume() {
    let state = RemoteInput {
        passthrough: true,
        ..video()
    }
    .state();
    assert!(!state.volume_enabled);
}

#[test]
fn the_state_shows_nothing_while_no_file_is_loaded() {
    for input in [
        RemoteInput {
            loading: true,
            ..video()
        },
        RemoteInput {
            has_media: false,
            ..video()
        },
    ] {
        let state = input.state();
        assert!(!state.media && !state.can_seek && !state.can_fullscreen);
        assert!(!state.previous && !state.next);
        assert!(state.title.is_empty() && state.audio.is_empty() && state.skip.is_none());
    }
}

#[test]
fn a_file_watch_tells_the_file_the_phones_saw() {
    let mut watch = FileWatch::<u32>::default();
    assert!(!watch.is_current(None));
    assert!(!watch.is_current(Some(1)));
    assert!(watch.observe(Some(1)));
    assert_eq!(watch.revision(), 1);
    assert!(watch.is_current(Some(1)));
    assert!(!watch.is_current(Some(2)), "another file loaded since");
    assert!(!watch.observe(Some(1)));
    assert_eq!(watch.revision(), 1);
    assert!(watch.observe(Some(2)));
    assert_eq!(watch.revision(), 2);
    assert!(watch.observe(None));
    assert!(!watch.is_current(None), "no file is no file to act on");
    watch.forget();
    assert!(!watch.is_current(None));
}
