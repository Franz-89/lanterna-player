use super::*;

const GIB: u64 = 1024 * 1024 * 1024;

fn need(lane: Lane) -> Need {
    Need {
        lane,
        memory: Some(0),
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
fn twelve_processors_give_six_workers() {
    let limits = twelve();
    assert_eq!(limits.light, 6);
    assert_eq!((limits.hardware, limits.processor), (2, 2));
    assert_eq!(limits.memory, GIB);
    let song = need(Lane::Light);
    assert_eq!(next(&[song], &[song; 5], &limits), Some(0));
    assert_eq!(next(&[song], &[song; 6], &limits), None);
}

#[test]
fn one_processor_gives_one() {
    assert_eq!(Limits::for_processors(1).light, 1);
    assert_eq!(Limits::for_processors(3).light, 1);
    assert!(Limits::of_this_computer().light >= 1);
}

#[test]
fn sixty_four_give_eight() {
    assert_eq!(Limits::for_processors(64).light, 8);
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
fn two_on_the_graphics_card() {
    let video = need(Lane::Hardware);
    assert_eq!(next(&[video], &[video], &twelve()), Some(0));
    assert_eq!(next(&[video], &[video; 2], &twelve()), None);
}

#[test]
fn one_above_1080p_on_the_processor() {
    let small = need(Lane::Processor);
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
fn the_memory_is_an_eighth_of_the_computers_within_its_bounds() {
    const G: u64 = 1 << 30;
    let of = |total, free| budget(Some(total * G), Some(free * G));
    assert_eq!(of(4, 3), G);
    assert_eq!(of(8, 6), G);
    assert_eq!(of(16, 10), 2 * G);
    assert_eq!(of(32, 20), 4 * G);
    assert_eq!(of(128, 100), 4 * G);
    // Never over half of what is free, and never under 1 GiB.
    assert_eq!(of(32, 6), 3 * G);
    assert_eq!(of(32, 1), G);
    assert_eq!(budget(None, Some(32 * G)), G);
    assert_eq!(budget(Some(32 * G), None), G);
    assert_eq!(budget(None, None), G);
}
