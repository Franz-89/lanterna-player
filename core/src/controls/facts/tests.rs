use super::*;
use crate::media::formats::MediaKind;

fn of(kind: MediaKind) -> BarFacts {
    BarFacts {
        has_media: true,
        profile: MediaProfile::for_kind(kind),
        has_duration: true,
        ..BarFacts::default()
    }
}

/// The names of the texts in place of the texts.
fn names(id: &'static str) -> &'static str {
    match id {
        "bar_tooltip_with_key" => "{label} ({key})",
        other => other,
    }
}

#[test]
fn the_bar_follows_what_the_menus_allow() {
    let video = of(MediaKind::Video);
    for id in [PlayPause, Seek, Elapsed, Total, Settings, Pip] {
        assert!(video.usable(id), "{id:?}");
        assert!(!BarFacts::default().usable(id), "{id:?}");
    }
    for id in [
        Previous, Next, Subtitles, Zoom, Motion, Slideshow, Info, Edit,
    ] {
        assert!(!video.usable(id), "{id:?}");
    }
    let more = BarFacts {
        has_previous: true,
        has_next: true,
        has_subtitles: true,
        ..video
    };
    assert!(
        [Previous, Next, Subtitles]
            .iter()
            .all(|id| more.usable(*id))
    );
    for id in [Mute, Volume, Cast, Fullscreen, Restore, Close] {
        assert!(BarFacts::default().usable(id), "{id:?}");
    }
    assert!(!of(MediaKind::Audio).usable(Pip));
}

#[test]
fn a_picture_turns_and_zooms_only_while_it_is_flat_and_settled() {
    let picture = of(MediaKind::Image);
    assert!(
        [Zoom, Rotate, Edit, Info]
            .iter()
            .all(|id| picture.usable(*id))
    );
    assert!(!picture.usable(Slideshow) && !picture.usable(Motion));
    let sphere = BarFacts {
        is_360: true,
        ..picture
    };
    assert!(!sphere.usable(Zoom) && !sphere.usable(Rotate) && !sphere.usable(Edit));
    let loading = BarFacts {
        loading: true,
        ..picture
    };
    assert!(loading.usable(Zoom) && !loading.usable(Rotate) && !loading.usable(Edit));
    for facts in [
        BarFacts {
            can_slideshow: true,
            ..picture
        },
        BarFacts {
            slideshow: true,
            ..picture
        },
    ] {
        assert!(facts.usable(Slideshow));
        assert_eq!(facts.active(Slideshow), facts.slideshow);
    }
}

#[test]
fn an_animation_gets_what_its_length_asks_for() {
    use crate::{ImageDetails, ImageFormat};

    let shown = |duration: f64, frames: Option<u32>| {
        let details = ImageDetails {
            format: Some(ImageFormat::Gif),
            animated: frames.is_some(),
            frame_count: frames,
            loop_count: Some(0),
            converted: false,
            motion: false,
            hdr: false,
        };
        let facts = BarFacts {
            profile: MediaProfile::for_parts(MediaKind::Image, duration, Some(&details)),
            ..of(MediaKind::Image)
        };
        let params = facts.layout_params(BarMode::Picture, 960.0, 0.0, (48.0, 56.0));
        let layout = super::super::bar_layout(&params);
        [PlayPause, Seek].map(|id| layout.rect(id).is_some())
    };
    assert_eq!(shown(0.0, None), [false, false]);
    assert_eq!(shown(0.0, Some(5)), [true, false]);
    assert_eq!(shown(15.0, Some(150)), [true, true]);
}

#[test]
fn a_file_without_a_length_shows_its_time_but_cannot_be_searched() {
    let live = BarFacts {
        has_duration: false,
        show_remaining: true,
        ..of(MediaKind::Video)
    };
    assert!(!live.enabled(Seek));
    assert!(live.enabled(Total) && !live.usable(Total));
    assert_eq!(live.name(Total, Platform::Windows), Some("acc_total"));
}

#[test]
fn names_say_what_a_click_does() {
    let playing = of(MediaKind::Video);
    let name = |facts: BarFacts, id| facts.name(id, Platform::Linux).unwrap();
    assert_eq!(name(playing, PlayPause), "acc_pause");
    let paused = BarFacts {
        paused: true,
        ..playing
    };
    assert_eq!(name(paused, PlayPause), "acc_play");
    let ended = BarFacts {
        ended: true,
        ..paused
    };
    assert_eq!(name(ended, PlayPause), "acc_replay");
    assert_eq!(name(BarFacts::default(), PlayPause), "acc_play");
    assert_eq!(name(playing, Subtitles), "subtitles_unavailable");
    assert_eq!(name(playing, Total), "acc_total");
    let remaining = BarFacts {
        show_remaining: true,
        ..playing
    };
    assert_eq!(name(remaining, Total), "acc_remaining");
    // A switch says its state itself.
    assert_eq!(name(playing, Slideshow), "slideshow");
    assert_eq!(
        playing.name(Slideshow, Platform::MacOs),
        Some("slideshow_start")
    );
    for id in WidgetId::BAR {
        for platform in Platform::ALL {
            let name = playing.name(id, platform).unwrap();
            assert!(text_ids().contains(&name), "{name}");
        }
    }
    for id in [Skip, NextPlay, OpenFile, Convert, Recent(0)] {
        assert_eq!(playing.name(id, Platform::Linux), None);
    }
}

#[test]
fn a_tooltip_names_the_key_that_does_the_same() {
    let facts = BarFacts {
        has_subtitles: true,
        ..of(MediaKind::Video)
    };
    let tip = |facts: BarFacts, id, scope| facts.tooltip(id, Platform::Windows, scope, &names);
    for (id, expected) in [
        (PlayPause, "acc_pause (k)"),
        (Previous, "acc_previous (p)"),
        (Mute, "acc_mute (m)"),
        (Subtitles, "acc_subtitles (c)"),
        (Pip, "picture_in_picture (i)"),
        (Fullscreen, "acc_fullscreen (f)"),
        (Settings, "settings_title"),
        (Cast, "acc_cast"),
        (Total, "show_remaining_time"),
        (Restore, "pip_restore"),
    ] {
        assert_eq!(tip(facts, id, KeyScope::Timed).as_deref(), Some(expected));
    }
    let none = BarFacts {
        has_subtitles: false,
        ..facts
    };
    assert_eq!(
        tip(none, Subtitles, KeyScope::Timed).as_deref(),
        Some("subtitles_unavailable")
    );
    // The button leads to the generation of subtitles, so it works like that of a file that has some.
    let offers = BarFacts {
        can_generate_subtitles: true,
        ..none
    };
    assert!(offers.usable(Subtitles) && !offers.active(Subtitles) && !none.usable(Subtitles));
    assert_eq!(
        tip(offers, Subtitles, KeyScope::Timed).as_deref(),
        Some("acc_subtitles (c)")
    );
    assert_eq!(tip(facts, Seek, KeyScope::Timed), None);
    assert_eq!(tip(facts, Volume, KeyScope::Timed), None);
    let picture = BarFacts {
        image_zoomed: true,
        ..of(MediaKind::Image)
    };
    for (id, expected) in [
        (Previous, "acc_previous (\u{2190})"),
        (Zoom, "zoom_fit (z)"),
        (Rotate, "rotate_clockwise (r)"),
        (Edit, "edit_picture (e)"),
        (Slideshow, "slideshow_start (Space)"),
    ] {
        let tip = tip(picture, id, KeyScope::Image).unwrap();
        assert_eq!(tip.replace("key_space", "Space"), expected);
    }
}

#[test]
fn the_buttons_of_a_model_follow_its_switches() {
    let mut model = of(MediaKind::Model);
    let own = [ResetView, Turntable, Wireframe];
    assert!(!own.iter().any(|id| model.usable(*id)), "nothing drawn yet");
    model.model = Some(ModelViewState {
        wireframe: false,
        auto_rotate: true,
        layers: crate::model3d::ModelLayers::NONE,
        available: crate::model3d::ModelLayers::NONE,
        triangles: true,
    });
    assert!(own.iter().all(|id| model.usable(*id)) && model.usable(Info));
    assert!(model.active(Turntable) && !model.active(Wireframe));
    model.model = Some(ModelViewState {
        wireframe: true,
        auto_rotate: false,
        layers: crate::model3d::ModelLayers::NONE,
        available: crate::model3d::ModelLayers::NONE,
        triangles: true,
    });
    assert!(!model.active(Turntable) && model.active(Wireframe) && !model.active(ResetView));
    assert!(own[1..].iter().all(|id| id.is_toggle()) && !ResetView.is_toggle());
    // A cloud has no triangles to show as edges.
    model.model = Some(ModelViewState {
        wireframe: false,
        auto_rotate: false,
        layers: crate::model3d::ModelLayers::NONE,
        available: crate::model3d::ModelLayers::NONE,
        triangles: false,
    });
    assert!(!model.usable(Wireframe) && model.usable(Turntable) && model.usable(ResetView));
    let tip = |id| model.tooltip(id, Platform::Linux, KeyScope::Model, &names);
    assert_eq!(tip(Wireframe).as_deref(), Some("model_wireframe (w)"));
    assert_eq!(tip(Info).as_deref(), Some("image_info (i)"));
    assert!(tip(Turntable).unwrap().starts_with("model_auto_rotate ("));
    assert!(tip(ResetView).unwrap().starts_with("reset_view ("));
    assert_eq!(
        model.name(Turntable, Platform::MacOs),
        Some("model_auto_rotate")
    );
}

#[test]
fn the_gear_of_a_model_is_on_only_when_the_file_has_a_layer() {
    use crate::model3d::{ModelLayer, ModelLayers};
    let mut model = of(MediaKind::Model);
    assert!(!model.enabled(Settings), "nothing drawn yet");
    let view = |available| ModelViewState {
        wireframe: false,
        auto_rotate: false,
        layers: available,
        available,
        triangles: true,
    };
    model.model = Some(view(ModelLayers::NONE));
    assert!(!model.enabled(Settings) && !model.usable(Settings));
    model.model = Some(view(ModelLayers::only(ModelLayer::Relief)));
    assert!(model.usable(Settings));
    model.gear_open = true;
    assert!(model.active(Settings));
    assert_eq!(
        model
            .tooltip(Settings, Platform::Windows, KeyScope::Model, &names)
            .as_deref(),
        Some("settings_title")
    );
    // Other files keep the gear whatever a model says.
    assert!(of(MediaKind::Video).enabled(Settings));
}

fn shows_transcript(facts: BarFacts) -> bool {
    let params = facts.layout_params(BarMode::Compact, 960.0, 0.0, (48.0, 56.0));
    crate::controls::bar_layout(&params)
        .rect(Transcript)
        .is_some()
}

#[test]
fn the_transcript_button_needs_an_open_audio_file() {
    let ready = of(MediaKind::Audio);
    assert!(shows_transcript(ready));
    assert!(ready.usable(Transcript));
    assert!(
        !BarFacts {
            has_media: false,
            ..ready
        }
        .usable(Transcript)
    );
    assert!(!ready.active(Transcript));
    assert!(
        BarFacts {
            transcript_open: true,
            ..ready
        }
        .active(Transcript)
    );
    assert_eq!(
        ready.name(Transcript, Platform::Windows),
        Some("transcript")
    );
    assert_eq!(
        ready.tooltip(Transcript, Platform::Windows, KeyScope::Timed, &names),
        Some("transcript".to_owned())
    );
}

#[test]
fn a_video_bar_has_no_transcript_button() {
    let video = of(MediaKind::Video);
    assert!(!shows_transcript(video));
    assert!(!video.usable(Transcript));
}
