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

/// The file of a selection with another one after it.
fn chosen_together() -> FileEndFacts {
    FileEndFacts {
        selection: true,
        ..facts()
    }
}

#[test]
fn files_chosen_together_play_one_after_another_and_stay_after_the_last() {
    assert_eq!(decide_file_end(chosen_together()), FileEnd::Advanced);
    assert_eq!(
        decide_file_end(FileEndFacts {
            is_last: true,
            ..chosen_together()
        }),
        FileEnd::Continue
    );
    // In picture-in-picture as well, also when no next episode may start (the setting is off).
    assert_eq!(
        decide_file_end(FileEndFacts {
            in_pip: true,
            ..chosen_together()
        }),
        FileEnd::Advanced
    );
    // The file after this one is on its way already: not twice.
    assert_eq!(
        decide_file_end(FileEndFacts {
            next_started: true,
            ..chosen_together()
        }),
        FileEnd::Continue
    );
}

#[test]
fn a_selection_follows_the_repeat_mode() {
    for is_last in [false, true] {
        let f = FileEndFacts {
            is_last,
            can_step: true,
            ..chosen_together()
        };
        assert_eq!(
            decide_file_end(FileEndFacts {
                repeat: Repeat::File,
                ..f
            }),
            FileEnd::Continue
        );
        assert_eq!(
            decide_file_end(FileEndFacts {
                repeat: Repeat::Folder,
                ..f
            }),
            FileEnd::Advanced
        );
    }
    // Any playlist repeats, but only where there is a file to step to (an address has none).
    let folder = FileEndFacts {
        repeat: Repeat::Folder,
        is_last: true,
        ..facts()
    };
    assert_eq!(decide_file_end(folder), FileEnd::Continue);
    assert_eq!(
        decide_file_end(FileEndFacts {
            can_step: true,
            ..folder
        }),
        FileEnd::Advanced
    );
}

#[test]
fn the_sleep_timer_and_a_cancelled_countdown_stop_a_selection() {
    for repeat in [Repeat::Off, Repeat::Folder] {
        let f = FileEndFacts {
            repeat,
            can_step: true,
            ..chosen_together()
        };
        assert_eq!(
            decide_file_end(FileEndFacts {
                sleep_stopped: true,
                ..f
            }),
            FileEnd::Stop
        );
        assert_eq!(
            decide_file_end(FileEndFacts {
                next_cancelled: true,
                ..f
            }),
            FileEnd::Stop
        );
    }
}

#[test]
fn an_open_panel_holds_the_next_episode_but_not_a_selection() {
    assert!(overlay_holds_next(true, true, false));
    assert!(!overlay_holds_next(true, true, true));
    assert!(!overlay_holds_next(true, false, false));
    assert!(!overlay_holds_next(false, true, false));
}

#[test]
fn on_a_tv_only_a_selection_goes_on() {
    assert_eq!(decide_tv_end(chosen_together()), FileEnd::Advanced);
    let episode = FileEndFacts {
        next_finished_at_end: true,
        sleep_plays_through: true,
        in_pip: true,
        autoplay_eligible: true,
        repeat: Repeat::Folder,
        ..facts()
    };
    assert_eq!(decide_tv_end(episode), FileEnd::Continue);
    let last = FileEndFacts {
        is_last: true,
        ..chosen_together()
    };
    assert_eq!(decide_tv_end(last), FileEnd::Continue);
    for stopped in [
        FileEndFacts {
            sleep_stopped: true,
            ..chosen_together()
        },
        FileEndFacts {
            next_cancelled: true,
            ..chosen_together()
        },
    ] {
        assert_eq!(decide_tv_end(stopped), FileEnd::Stop);
    }
    assert_eq!(
        decide_tv_end(FileEndFacts {
            repeat: Repeat::File,
            ..chosen_together()
        }),
        FileEnd::Continue
    );
}

#[test]
fn an_open_question_holds_the_next_file_until_it_is_answered() {
    let question = FileEndFacts {
        question_open: true,
        ..facts()
    };
    // Whatever makes the next file due.
    for due in [
        FileEndFacts {
            selection: true,
            ..question
        },
        FileEndFacts {
            next_finished_at_end: true,
            ..question
        },
        FileEndFacts {
            sleep_plays_through: true,
            ..question
        },
        FileEndFacts {
            repeat: Repeat::Folder,
            can_step: true,
            ..question
        },
        // No countdown could show under the question.
        FileEndFacts {
            autoplay_eligible: true,
            ..question
        },
    ] {
        assert_eq!(decide_file_end(due), FileEnd::Wait, "{due:?}");
        let answered = FileEndFacts {
            question_open: false,
            held: true,
            ..facts()
        };
        assert_eq!(decide_file_end(answered), FileEnd::Advanced);
        // Another question came, or the timer ran out meanwhile.
        assert_eq!(
            decide_file_end(FileEndFacts {
                question_open: true,
                ..answered
            }),
            FileEnd::Wait
        );
        assert_eq!(
            decide_file_end(FileEndFacts {
                sleep_stopped: true,
                ..answered
            }),
            FileEnd::Stop
        );
    }
    // Nothing is due: nothing waits. What stops playback stops it under a question too.
    assert_eq!(decide_file_end(question), FileEnd::Continue);
    assert_eq!(
        decide_file_end(FileEndFacts {
            next_cancelled: true,
            selection: true,
            ..question
        }),
        FileEnd::Stop
    );
    assert_eq!(
        decide_tv_end(FileEndFacts {
            selection: true,
            ..question
        }),
        FileEnd::Wait
    );
}

#[test]
fn a_held_end_is_decided_once_answered_unless_the_user_went_on() {
    use HeldEnd::{Here, OnTv};
    use HeldEndPlan::{Decide, Forget, Keep};
    assert_eq!(held_end_plan(Here, true, true, true, false), Keep);
    assert_eq!(held_end_plan(Here, false, true, true, false), Decide);
    assert_eq!(held_end_plan(OnTv, true, false, true, false), Keep);
    assert_eq!(held_end_plan(OnTv, false, false, true, false), Decide);
    for question in [true, false] {
        // Played again here, or cast.
        assert_eq!(held_end_plan(Here, question, false, false, false), Forget);
        assert_eq!(held_end_plan(Here, question, true, true, true), Forget);
        assert_eq!(held_end_plan(OnTv, question, false, false, false), Forget);
        assert_eq!(held_end_plan(OnTv, question, false, true, true), Forget);
    }
}
