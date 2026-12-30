use super::*;
use crate::strings::{Lang, set_language};
use lanterna_core::media::formats::MediaKind;

fn video() -> BarFacts {
    BarFacts {
        has_media: true,
        loading: false,
        profile: core_profile(MediaKind::Video),
        is360: false,
        has_duration: true,
        paused: false,
        ended: false,
        muted: false,
        has_previous: true,
        has_next: false,
        has_subtitles: false,
        subtitles_on: false,
        can_generate_subtitles: false,
        image_zoomed: false,
        can_slideshow: false,
        slideshow: false,
        can_motion: false,
        motion: false,
        image_info_open: false,
        edit_open: false,
        model: None,
        gear_open: true,
        cast_available: false,
        casting: false,
        transcript_open: false,
        fullscreen: false,
        show_remaining: true,
    }
}

fn core_profile(kind: MediaKind) -> MediaProfile {
    lanterna_core::MediaProfile::for_kind(kind).into()
}

#[test]
fn every_control_crosses_with_its_state_and_a_name_in_the_language_of_the_interface() {
    set_language(Lang::En);
    let states = bar_controls(video());
    assert_eq!(states.len(), core::WidgetId::BAR.len());
    for state in &states {
        assert_eq!(BarControl::of(state.control.into()), Some(state.control));
        assert!(
            !state.name.is_empty() && !state.name.contains('_'),
            "{state:?}"
        );
    }
    let of = |control| states.iter().find(|s| s.control == control).unwrap();
    assert!(of(BarControl::Previous).usable && !of(BarControl::Next).usable);
    assert!(of(BarControl::Settings).active);
    assert_eq!(of(BarControl::Total).name, "Time remaining");
    assert_eq!(of(BarControl::Slideshow).name, "Start slideshow");
    assert_eq!(
        bar_tooltip(BarControl::PlayPause, video(), KeyScope::Timed).as_deref(),
        Some("Pause (k)")
    );
    assert_eq!(BarControl::of(core::WidgetId::Skip), None);
}

#[test]
fn a_layout_crosses_whole() {
    let params = BarLayoutParams {
        width: 960.0,
        mode: BarMode::Timeline,
        pip_allowed: true,
        cast: true,
        transcript: false,
        motion: false,
        play_pause: true,
        timeline: true,
        elapsed_width: 48.0,
        total_width: 56.0,
    };
    let layout = bar_layout(params, 1.0);
    assert_eq!((layout.width, layout.controls.len()), (960.0, 13));
    let seek = layout
        .controls
        .iter()
        .find(|c| c.control == BarControl::Seek)
        .unwrap();
    assert_eq!((seek.frame.x, seek.frame.width), (316.0, 360.0));
}

#[test]
fn the_volume_crosses_with_its_marks() {
    let marks = volume_marks(64.0, 100.0, 6.0);
    assert!(marks.notch && marks.normal_end < marks.knob && marks.knob < marks.boost_start);
    assert_eq!(volume_at(64.0, marks.knob, false), 100.0);
    assert!(!volume_marks(64.0, 20.0, 6.0).notch);
}
