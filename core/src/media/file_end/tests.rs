use super::*;

fn facts() -> FileEndFacts {
    FileEndFacts::default()
}

#[test]
fn nothing_to_say_leaves_the_usual_rules() {
    assert_eq!(decide_file_end(facts()), FileEnd::Continue);
}

#[test]
fn a_stopped_sleep_timer_or_an_open_panel_stop_before_anything_else() {
    let all = FileEndFacts {
        next_finished_at_end: true,
        in_pip: true,
        autoplay_eligible: true,
        sleep_plays_through: true,
        ..facts()
    };
    assert_eq!(
        decide_file_end(FileEndFacts {
            sleep_stopped: true,
            ..all
        }),
        FileEnd::Stop
    );
    assert_eq!(
        decide_file_end(FileEndFacts {
            overlay_held: true,
            ..all
        }),
        FileEnd::Stop
    );
    assert_eq!(decide_file_end(all), FileEnd::Advanced);
}

#[test]
fn a_countdown_that_ran_out_with_the_file_starts_the_next_one() {
    let f = FileEndFacts {
        next_finished_at_end: true,
        ..facts()
    };
    assert_eq!(decide_file_end(f), FileEnd::Advanced);
    // Even a cancelled flag does not beat it: the countdown is checked first.
    assert_eq!(
        decide_file_end(FileEndFacts {
            next_cancelled: true,
            ..f
        }),
        FileEnd::Advanced
    );
}

#[test]
fn a_cancelled_next_episode_stops_even_with_end_of_playlist_or_pip() {
    let f = FileEndFacts {
        next_cancelled: true,
        sleep_plays_through: true,
        in_pip: true,
        autoplay_eligible: true,
        ..facts()
    };
    assert_eq!(decide_file_end(f), FileEnd::Stop);
}

#[test]
fn picture_in_picture_starts_the_next_episode_only_when_the_countdown_was_allowed() {
    let pip = FileEndFacts {
        in_pip: true,
        ..facts()
    };
    assert_eq!(decide_file_end(pip), FileEnd::Continue);
    assert_eq!(
        decide_file_end(FileEndFacts {
            autoplay_eligible: true,
            ..pip
        }),
        FileEnd::Advanced
    );
    // Not in picture-in-picture the countdown decides, not the end of the file.
    assert_eq!(
        decide_file_end(FileEndFacts {
            autoplay_eligible: true,
            ..facts()
        }),
        FileEnd::Continue
    );
    // Already started for this file: not twice.
    assert_eq!(
        decide_file_end(FileEndFacts {
            autoplay_eligible: true,
            next_started: true,
            ..pip
        }),
        FileEnd::Continue
    );
}

#[test]
fn end_of_playlist_plays_on_until_the_last_file() {
    let f = FileEndFacts {
        sleep_plays_through: true,
        ..facts()
    };
    assert_eq!(decide_file_end(f), FileEnd::Advanced);
    assert_eq!(
        decide_file_end(FileEndFacts { is_last: true, ..f }),
        FileEnd::Continue
    );
}
