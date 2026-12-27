use super::*;

const GIB: u64 = 1024 * 1024 * 1024;
const HD: (u32, u32) = (1920, 1080);
const UHD: (u32, u32) = (3840, 2160);
const EIGHT_K: (u32, u32) = (7680, 4320);

fn room(processors: usize, total: u64, free: u64) -> Room {
    let memory = Some(Memory {
        total: total * GIB,
        free: free * GIB,
    });
    Room { processors, memory }
}

fn level(size: (u32, u32), ten_bit: bool, room: Room) -> Option<Option<u8>> {
    threads(size, ten_bit, 0, room).map(|threads| threads.level)
}

#[test]
fn it_works_at_full_speed_wherever_there_is_room() {
    for (size, free) in [((640, 360), 2), (HD, 3), (UHD, 8), (EIGHT_K, 28)] {
        assert_eq!(
            level(size, true, room(12, 32, free)),
            Some(None),
            "{size:?}"
        );
    }
    // Where the system does not say, nothing is held back.
    assert_eq!(level(EIGHT_K, true, Room::default()), Some(None));
}

#[test]
fn it_works_less_at_once_where_the_memory_asks_for_it() {
    for (size, free, expected) in [
        (HD, 2, 4),
        (HD, 1, 1),
        (UHD, 7, 4),
        (UHD, 5, 3),
        (UHD, 4, 2),
        (UHD, 3, 1),
        (EIGHT_K, 22, 4),
        (EIGHT_K, 16, 3),
        (EIGHT_K, 12, 2),
        (EIGHT_K, 9, 1),
    ] {
        let found = level(size, true, room(12, 32, free));
        assert_eq!(found, Some(Some(expected)), "{size:?} with {free}");
    }
    // Eight bits take less.
    assert_eq!(level(UHD, false, room(12, 32, 6)), Some(None));
}

#[test]
fn many_processors_take_more_by_themselves() {
    assert_eq!(level(UHD, true, room(32, 64, 12)), Some(None));
    assert_eq!(level(UHD, true, room(32, 64, 8)), Some(Some(5)));
}

#[test]
fn a_picture_too_large_for_the_computer_is_not_encoded() {
    assert_eq!(level(EIGHT_K, true, room(4, 8, 6)), None);
    assert_eq!(level(EIGHT_K, true, room(12, 12, 7)), None);
    assert_eq!(level(UHD, true, room(4, 4, 2)), None);
    // What is not free now can be made so where the computer has twice as much.
    assert_eq!(level(UHD, true, room(4, 8, 1)), Some(Some(1)));
    assert_eq!(level(HD, true, room(4, 4, 0)), Some(Some(1)));
    // What a computer of 16 GB says it has.
    let memory = Some(Memory {
        total: 157 * GIB / 10,
        free: 6 * GIB,
    });
    let processors = 12;
    let found = level(EIGHT_K, true, Room { processors, memory });
    assert_eq!(found, Some(Some(1)));
}

#[test]
fn what_it_takes_is_no_less_than_what_was_measured() {
    // GiB of a run of the bundled `ffmpeg` with ten bits, reading HEVC of the same size: 1 thread and full.
    for (size, least, full) in [(HD, 0.67, 1.99), (UHD, 2.46, 7.09), (EIGHT_K, 7.71, 24.4)] {
        for (free, measured) in [(0, least), (64, full)] {
            let taken = threads(size, true, 0, room(12, 64, free)).unwrap().memory as f64;
            let taken = taken / GIB as f64;
            assert!(
                taken >= measured && taken < measured * if size == HD { 1.3 } else { 1.05 },
                "{size:?}: {taken}"
            );
        }
    }
}

#[test]
fn reading_a_larger_picture_than_is_encoded_takes_more() {
    let of = |size, source, deep| reading(source, size, deep);
    let small = (1920, 1080);
    assert_eq!(of(small, small, true), 0);
    assert_eq!(of(small, (3840, 2160), false), 3 * 1920 * 1080 * 80);
    assert_eq!(of(small, (3840, 2160), true), 3 * 1920 * 1080 * 112);
    let room = room(12, 64, 1);
    let alone = threads(small, true, 0, room).unwrap();
    let read = threads(small, true, 1_000_000_000, room).unwrap();
    assert!(read.memory > alone.memory || read.level < alone.level);
}
