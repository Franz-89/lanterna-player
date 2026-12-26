use super::*;

const GIB: u64 = 1024 * 1024 * 1024;

fn need(lane: Lane) -> Need {
    Need {
        lane,
        memory: Some(0),
        av1: 0,
        above_1080p: false,
    }
}

fn picture(memory: Option<u64>) -> Need {
    Need {
        memory,
        ..need(Lane::Light)
    }
}

fn twelve() -> Limits {
    Limits::for_processors(12)
}

#[test]
fn a_share_of_the_processors_is_left_free() {
    for (processors, light) in [
        (1, 1),
        (2, 1),
        (3, 2),
        (4, 3),
        (8, 7),
        (12, 10),
        (16, 14),
        (32, 27),
        (64, 32),
        (256, 32),
    ] {
        assert_eq!(
            Limits::for_processors(processors).light,
            light,
            "{processors} processors"
        );
    }
    assert!(Limits::of_this_computer().light >= 1);
}

#[test]
fn as_many_light_files_run_as_the_limit_says() {
    let limits = twelve();
    assert_eq!((limits.hardware, limits.processor), (2, 2));
    assert_eq!(limits.memory, GIB);
    let song = need(Lane::Light);
    assert_eq!(next(&[song], &[song; 9], &limits), Some(0));
    assert_eq!(next(&[song], &[song; 10], &limits), None);
}

#[test]
fn the_videos_read_at_once_follow_the_memory() {
    let with = |light, memory| Limits {
        light,
        memory,
        ..twelve()
    };
    for (memory, reads) in [(1, 1), (GIB, 5), (2 * GIB, 10), (4 * GIB, 20)] {
        assert_eq!(with(32, memory).video_reads(), reads, "{memory} bytes");
    }
    assert_eq!(with(3, 4 * GIB).video_reads(), 3);
}

#[test]
fn lanes_do_not_overlap() {
    use Lane::*;
    let limits = twelve();
    let waiting = [need(Processor), need(Hardware), need(Copy), need(Light)];
    // With nothing running, the lanes come in their order whatever the list says.
    assert_eq!(next(&waiting, &[], &limits), Some(3));
    assert_eq!(next(&waiting[..3], &[], &limits), Some(2));
    assert_eq!(next(&waiting[..2], &[], &limits), Some(1));
    assert_eq!(next(&waiting[..1], &[], &limits), Some(0));
    for (running, same) in [(Light, 3), (Hardware, 1)] {
        assert_eq!(next(&waiting, &[need(running)], &limits), Some(same));
    }
    assert_eq!(next(&waiting[..3], &[need(Light)], &limits), None);
    assert_eq!(next(&[need(Copy)], &[need(Copy)], &limits), None);
    assert_eq!(next(&[], &[], &limits), None);
}

#[test]
fn two_videos_at_once_and_one_above_1080p() {
    for lane in [Lane::Hardware, Lane::Processor] {
        let small = need(lane);
        let large = Need {
            above_1080p: true,
            ..small
        };
        assert_eq!(next(&[small], &[small], &twelve()), Some(0));
        assert_eq!(next(&[small], &[small; 2], &twelve()), None);
        assert_eq!(next(&[large], &[], &twelve()), Some(0));
        assert_eq!(next(&[small], &[large], &twelve()), None);
        assert_eq!(next(&[large], &[small], &twelve()), None);
        // The large one waits, the small one behind it does not.
        assert_eq!(next(&[large, small], &[small], &twelve()), Some(1));
    }
}

#[test]
fn videos_that_hold_too_much_together_run_one_after_the_other() {
    let gif = |memory| Need {
        memory: Some(memory),
        ..need(Lane::Processor)
    };
    let (half, more) = (gif(GIB / 2), gif(GIB / 2 + 1));
    assert_eq!(next(&[half], &[half], &twelve()), Some(0));
    assert_eq!(next(&[more], &[half], &twelve()), None);
    assert_eq!(next(&[gif(2 * GIB)], &[], &twelve()), Some(0));
}

#[test]
fn a_picture_over_the_memory_limit_runs_alone() {
    let (large, small) = (picture(Some(2 * GIB)), picture(Some(GIB / 4)));
    assert_eq!(next(&[large], &[], &twelve()), Some(0));
    assert_eq!(next(&[large], &[small], &twelve()), None);
    assert_eq!(next(&[small], &[large], &twelve()), None);
    assert_eq!(next(&[large, small], &[small], &twelve()), Some(1));
    assert_eq!(next(&[small], &[small; 3], &twelve()), Some(0));
    assert_eq!(next(&[small], &[small; 4], &twelve()), None);
}

#[test]
fn unknown_memory_runs_alone() {
    let (unknown, small) = (picture(None), picture(Some(1)));
    assert_eq!(next(&[unknown], &[], &twelve()), Some(0));
    assert_eq!(next(&[unknown], &[small], &twelve()), None);
    assert_eq!(next(&[small], &[unknown], &twelve()), None);
}

#[test]
fn two_videos_by_svt_av1_run_together_where_the_computer_has_enough_for_both() {
    let av1 = Need {
        av1: 2 * GIB,
        ..need(Lane::Processor)
    };
    let with = |processors, av1_memory| Limits {
        av1_memory,
        ..Limits::for_processors(processors)
    };
    assert_eq!(next(&[av1], &[av1], &with(12, 4 * GIB)), Some(0));
    assert_eq!(next(&[av1], &[av1], &with(12, 4 * GIB - 1)), None);
    assert_eq!(next(&[av1], &[av1], &with(8, u64::MAX)), Some(0));
    assert_eq!(next(&[av1], &[av1], &with(7, u64::MAX)), None);
    // Alone it always runs, and a GIF is none of it.
    assert_eq!(next(&[av1], &[], &with(4, 0)), Some(0));
    let gif = need(Lane::Processor);
    assert_eq!(next(&[gif], &[gif], &with(4, 0)), Some(0));
}

#[test]
fn the_memory_is_an_eighth_of_the_computers_within_its_bounds() {
    let of = |total, free| {
        budget(Some(Memory {
            total: total * GIB,
            free: free * GIB,
        }))
    };
    assert_eq!(of(4, 3), GIB);
    assert_eq!(of(8, 6), GIB);
    assert_eq!(of(16, 10), 2 * GIB);
    assert_eq!(of(32, 20), 4 * GIB);
    assert_eq!(of(128, 100), 4 * GIB);
    // Never over half of what is free, and never under 1 GiB.
    assert_eq!(of(32, 6), 3 * GIB);
    assert_eq!(of(32, 1), GIB);
    assert_eq!(budget(None), GIB);
}

#[test]
fn the_budget_of_the_pictures_and_that_of_the_gifs_of_videos_are_two() {
    let limits = |memory, gif_memory| Limits {
        memory,
        gif_memory,
        ..Limits::for_processors(12)
    };
    let holding = |lane, memory| Need {
        memory: Some(memory),
        ..need(lane)
    };
    let (picture, gif) = (Lane::Light, Lane::Processor);
    for (lane, limits) in [(picture, limits(4 * GIB, GIB)), (gif, limits(GIB, 4 * GIB))] {
        let two = holding(lane, 2 * GIB);
        assert_eq!(next(&[two], &[two], &limits), Some(0), "{lane:?}");
    }
    for (lane, limits) in [(picture, limits(GIB, 4 * GIB)), (gif, limits(4 * GIB, GIB))] {
        let two = holding(lane, 2 * GIB);
        assert_eq!(next(&[two], &[two], &limits), None, "{lane:?}");
        assert_eq!(next(&[two], &[], &limits), Some(0), "{lane:?}");
    }
}
