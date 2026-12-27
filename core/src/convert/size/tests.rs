use super::*;

#[test]
fn only_the_longest_side_is_brought_within_the_size() {
    assert_eq!(Size::FullHd.fit((4032, 3024)), Some((1920, 1440)));
    assert_eq!(Size::FullHd.fit((2160, 3840)), Some((1080, 1920)));
    assert_eq!(Size::Hd.fit((20_000, 1000)), Some((1280, 64)));
    // A side never becomes 0.
    assert_eq!(Size::Hd.fit((5000, 1)), Some((1280, 1)));
    assert_eq!(Size::Hd.fit((1, 5000)), Some((1, 1280)));
}

#[test]
fn nothing_is_made_larger_or_touched_without_need() {
    assert_eq!(Size::FullHd.fit((1920, 1080)), None);
    assert_eq!(Size::Uhd.fit((800, 600)), None);
    assert_eq!(Size::Original.fit((20_000, 1000)), None);
    assert_eq!(Size::Hd.fit((0, 0)), None);
}

#[test]
fn sides_are_rounded_to_the_nearest() {
    // 1000 x 2000 / 3000 is 666.7, and 1000 x 1000 / 3000 is 333.3.
    assert_eq!(Size::Custom(1000).fit((3000, 2000)), Some((1000, 667)));
    assert_eq!(Size::Custom(1000).fit((3000, 1000)), Some((1000, 333)));
    assert_eq!(
        Size::Custom(7680).fit((u32::MAX, u32::MAX)),
        Some((7680, 7680))
    );
}

#[test]
fn the_longest_side_of_each_size() {
    assert_eq!(Size::default(), Size::Original);
    let sizes = [
        Size::Original,
        Size::Uhd,
        Size::FullHd,
        Size::Hd,
        Size::Custom(640),
    ];
    assert_eq!(
        sizes.map(Size::longest),
        [None, Some(3840), Some(1920), Some(1280), Some(640)]
    );
}

#[test]
fn the_steps_go_up_and_down_the_list() {
    assert_eq!(
        Size::STEPS,
        [
            320, 480, 640, 800, 1024, 1200, 1280, 1600, 1920, 2048, 2560, 3000, 3840, 5120, 7680
        ]
    );
    assert_eq!(Size::Custom(1600).larger(), Some(Size::Custom(1920)));
    assert_eq!(Size::FullHd.smaller(), Some(Size::Custom(1600)));
    assert_eq!(Size::Custom(320).smaller(), None);
    assert_eq!(Size::Custom(7680).larger(), None);
    assert_eq!(Size::Original.smaller(), None);
    assert_eq!(Size::Original.larger(), None);
}

#[test]
fn custom_starts_from_the_size_of_now() {
    assert_eq!(Size::Original.custom(), Size::Custom(1600));
    assert_eq!(Size::Uhd.custom(), Size::Custom(3840));
    assert_eq!(Size::FullHd.custom(), Size::Custom(1920));
    assert_eq!(Size::Hd.custom(), Size::Custom(1280));
    assert_eq!(Size::Custom(800).custom(), Size::Custom(800));
}

#[test]
fn each_size_is_saved_and_read_back() {
    for (size, id) in [
        (Size::Original, "original"),
        (Size::Uhd, "4k"),
        (Size::FullHd, "1080p"),
        (Size::Hd, "720p"),
    ] {
        assert_eq!(size.id(), id);
        assert_eq!(Size::from_id(id), Some(size));
    }
    for step in Size::STEPS {
        let size = Size::Custom(step);
        assert_eq!(size.id(), format!("custom:{step}"));
        assert_eq!(Size::from_id(&size.id()), Some(size));
    }
}

#[test]
fn a_size_that_is_not_known_is_not_read() {
    for id in ["custom:0", "custom:abc", "custom:1733", "custom:", "", "8k"] {
        assert_eq!(Size::from_id(id), None, "{id}");
    }
}

#[test]
fn sound_has_no_size() {
    use crate::convert::{Choice, Format, Kind, Quality};
    for &format in Format::all_for(Kind::Picture) {
        assert!(format.has_size(Kind::Picture), "{format:?}");
    }
    for &format in Format::all_for(Kind::Video) {
        let pictures = matches!(
            format,
            Format::Mp4 | Format::Mkv | Format::Mov | Format::WebM | Format::Gif
        );
        assert_eq!(format.has_size(Kind::Video), pictures, "{format:?}");
    }
    for &format in Format::all_for(Kind::Audio) {
        assert!(!format.has_size(Kind::Audio), "{format:?}");
    }
    let choice = |format| Choice {
        format,
        quality: Quality::High,
        size: Size::Hd,
    };
    assert_eq!(choice(Format::Png).size_for(Kind::Picture), Size::Hd);
    assert_eq!(choice(Format::Gif).size_for(Kind::Video), Size::Hd);
    assert_eq!(choice(Format::Mp3).size_for(Kind::Video), Size::Original);
    assert_eq!(choice(Format::Mp3).size_for(Kind::Audio), Size::Original);
}
