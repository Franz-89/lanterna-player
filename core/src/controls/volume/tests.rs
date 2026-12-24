use super::*;

#[test]
fn the_knob_comes_back_to_the_volume_it_stands_for() {
    for width in [8.0, 48.0, 64.0, 84.0] {
        let track = VolumeTrack::new(width, false);
        let mut last = -1.0;
        for volume in 0..=130 {
            let volume = f64::from(volume);
            let knob = track.knob(volume);
            assert!(
                (0.0..=1.0).contains(&knob) && knob > last,
                "{width} {volume}"
            );
            assert_eq!(track.volume(knob, false), volume, "{width}");
            last = knob;
        }
        assert_eq!((track.knob(0.0), track.knob(130.0)), (0.0, 1.0));
        assert_eq!(track.knob(500.0), 1.0);
    }
}

#[test]
fn the_gap_is_100_and_a_drag_stays_there_from_close_by() {
    let track = VolumeTrack::new(84.0, false);
    let (normal_end, boost_start) = track.parts.unwrap();
    assert!((84.0 * (boost_start - normal_end) - CHAPTER_GAP).abs() < 1e-3);
    assert_eq!(track.volume((normal_end + boost_start) / 2.0, false), 100.0);
    for (volume, dragged) in [(97.0, 100.0), (103.0, 100.0), (96.0, 96.0), (104.0, 104.0)] {
        assert_eq!(track.volume(track.knob(volume), true), dragged);
        assert_eq!(track.volume(track.knob(volume), false), volume);
    }
}

#[test]
fn the_volume_of_a_tv_stops_at_100_on_a_plain_track() {
    let track = VolumeTrack::new(84.0, true);
    assert_eq!((track.parts, track.limit()), (None, 100.0));
    assert_eq!((track.knob(50.0), track.knob(130.0)), (0.5, 1.0));
    assert_eq!(
        (track.volume(0.98, true), track.volume(2.0, true)),
        (98.0, 100.0)
    );
    assert_eq!(track.notch(Rect::new(0.0, 0.0, 84.0, 4.0), 64.0, 6.0), None);
}

#[test]
fn the_notch_shows_while_the_knob_covers_the_gap() {
    let track = VolumeTrack::new(84.0, false);
    let area = Rect::new(10.0, 20.0, 84.0, 4.0);
    let notch = |volume: f64| track.notch(area, area.x + area.w * track.knob(volume), 6.0);
    let at_100 = notch(100.0).unwrap();
    assert!((at_100.w - CHAPTER_GAP).abs() < 1e-3);
    assert_eq!((at_100.y, at_100.h), (16.0, 12.0));
    assert!(notch(95.0).is_some() && notch(105.0).is_some());
    assert!(notch(60.0).is_none() && notch(125.0).is_none());
}

#[test]
fn leaving_before_it_has_opened_forgets_it() {
    let mut opening = VolumeOpening::default();
    assert_eq!(opening.follow(true, true, 0.0), VolumeStep::Open);
    assert!(opening.is_open(0.0));
    assert_eq!(opening.follow(true, true, 0.3), VolumeStep::Keep);
    assert_eq!(opening.follow(false, true, 0.0), VolumeStep::Cancel);
    assert!(!opening.is_open(0.0));
    assert_eq!(opening.follow(false, true, 0.0), VolumeStep::Keep);
}

#[test]
fn it_closes_a_moment_after_the_pointer_left_and_at_once_with_the_controls() {
    let mut opening = VolumeOpening::default();
    opening.follow(true, true, 0.0);
    assert_eq!(opening.follow(false, true, 1.0), VolumeStep::CloseLater);
    // The moment is running: the next report changes nothing.
    assert_eq!(opening.follow(false, true, 1.0), VolumeStep::Keep);
    assert!(opening.closing && opening.is_open(1.0));
    // Coming back stops it.
    assert_eq!(opening.follow(true, true, 1.0), VolumeStep::Open);
    assert!(!opening.closing);
    opening.follow(false, true, 1.0);
    assert!(opening.closes());
    // It is closing by itself now.
    assert_eq!(opening.follow(false, true, 0.5), VolumeStep::Keep);
    opening.follow(true, true, 0.5);
    assert_eq!(opening.follow(false, false, 0.7), VolumeStep::CloseNow);
    assert_eq!(opening, VolumeOpening::default());
}
