use std::fs;
use std::path::Path;

use super::*;
use crate::convert::{Capabilities, Quality, Size};
use crate::image::export::picture_facts;

/// The facts of a 40x30 picture `name`, written by the writer of its extension.
fn facts_of(dir: &Path, name: &str, alpha: bool) -> PictureFacts {
    let source = dir.join("source.png");
    let colour = image::Rgba([1, 2, 3, if alpha { 0 } else { 255 }]);
    image::RgbaImage::from_pixel(40, 30, colour)
        .save(&source)
        .unwrap();
    let path = dir.join(name);
    let format = Format::from_id(path.extension().unwrap().to_str().unwrap()).unwrap();
    let cancel = AtomicBool::new(false);
    let readers = Readers::new(None, &dir.join("cache"));
    let choice = Choice {
        format,
        quality: Quality::High,
        size: Default::default(),
    };
    let to = dir.join("made");
    readers
        .convert(&source, choice, &Encoders::default(), &to, &cancel, &|_| {})
        .unwrap();
    fs::rename(to, &path).unwrap();
    picture_facts(&path).unwrap()
}

fn planned(facts: &PictureFacts, format: Format, quality: Quality) -> Plan {
    plan_picture(
        facts,
        Choice {
            format,
            quality,
            size: Default::default(),
        },
        &Encoders::default(),
    )
}

#[test]
fn a_jpg_is_skipped_at_high_and_made_again_at_small() {
    let dir = tempfile::tempdir().unwrap();
    let jpg = facts_of(dir.path(), "a.jpg", false);
    let skipped = Plan::Skip(Skip::SameFormat);
    assert_eq!(planned(&jpg, Format::Jpg, Quality::High), skipped);
    for quality in [Quality::Medium, Quality::Small] {
        assert!(matches!(planned(&jpg, Format::Jpg, quality), Plan::Work(_)));
    }
    // Lossless formats, and GIF which has no quality, are never made again.
    for (name, format) in [
        ("a.png", Format::Png),
        ("a.bmp", Format::Bmp),
        ("a.tiff", Format::Tiff),
        ("a.tga", Format::Tga),
        ("a.qoi", Format::Qoi),
        ("a.gif", Format::Gif),
    ] {
        let facts = facts_of(dir.path(), name, false);
        for quality in [Quality::High, Quality::Small] {
            assert_eq!(planned(&facts, format, quality), skipped, "{name}");
        }
    }
}

#[test]
fn a_photo_of_two_lenses_is_never_in_the_format_already() {
    let dir = tempfile::tempdir().unwrap();
    let plain = facts_of(dir.path(), "a.jpg", false);
    let lenses = PictureFacts {
        unrolled: true,
        size: Some((6080, 3040)),
        ..plain
    };
    let Plan::Work(jpg) = planned(&lenses, Format::Jpg, Quality::High) else {
        panic!("not planned");
    };
    assert!(!jpg.lost.contains(&Loss::Spherical));
    let Plan::Work(bmp) = planned(&lenses, Format::Bmp, Quality::High) else {
        panic!("not planned");
    };
    assert!(bmp.lost.contains(&Loss::Spherical));
}

#[test]
fn the_plan_says_what_is_lost_and_what_it_takes() {
    let dir = tempfile::tempdir().unwrap();
    let png = facts_of(dir.path(), "a.png", true);
    let Plan::Work(work) = planned(&png, Format::Jpg, Quality::High) else {
        panic!("not planned");
    };
    assert_eq!(work.lane, Lane::Light);
    assert_eq!(work.lost, [Loss::Transparency]);
    assert!(matches!(work.task, Task::Picture { memory: Some(bytes), .. } if bytes > 40 * 30));
}

#[test]
fn a_format_of_sound_and_a_picture_too_large_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_of(dir.path(), "a.png", false);
    assert_eq!(
        planned(&facts, Format::Mp3, Quality::High),
        Plan::Refuse(Refusal::NotOffered(Format::Mp3))
    );
    // Without SVT-AV1 an AVIF stops at 24 megapixels.
    facts.size = Some((6000, 4001));
    assert_eq!(
        planned(&facts, Format::Avif, Quality::High),
        Plan::Refuse(Refusal::TooLarge)
    );
    facts.size = Some((16_384, 10));
    assert_eq!(
        planned(&facts, Format::WebP, Quality::High),
        Plan::Refuse(Refusal::TooLarge)
    );
}

#[test]
fn a_picture_of_unknown_size_takes_unknown_memory() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_of(dir.path(), "a.png", false);
    facts.size = None;
    let Plan::Work(work) = planned(&facts, Format::Jpg, Quality::High) else {
        panic!("not planned");
    };
    assert!(matches!(work.task, Task::Picture { memory: None, .. }));
}

#[test]
fn a_gone_file_is_missing_and_the_reader_stays() {
    let dir = tempfile::tempdir().unwrap();
    let readers = Readers::new(None, dir.path());
    let cancel = AtomicBool::new(false);
    let choice = Choice {
        format: Format::Jpg,
        quality: Quality::High,
        size: Default::default(),
    };
    for _ in 0..2 {
        let done = readers.convert(
            &dir.path().join("gone.png"),
            choice,
            &Encoders::default(),
            &dir.path().join("out.jpg"),
            &cancel,
            &|_| {},
        );
        assert_eq!(done, Err(Failure::Missing));
    }
    assert_eq!(lock(&readers.idle).len(), 1);
    readers.close();
    assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[test]
fn the_memory_is_not_under_what_was_measured_and_lets_two_photos_run() {
    let dir = tempfile::tempdir().unwrap();
    let caps = Capabilities::from_lists(" V....D libsvtav1   AV1", "");
    let svt = Encoders::of(Path::new("ffmpeg"), &caps);
    let mib = |facts: &PictureFacts, format| memory(facts, format, None, &svt).unwrap() >> 20;
    let mut photo = facts_of(dir.path(), "a.jpg", false);
    // Two phone photos of 12 megapixels fit in the gigabyte together, whatever they become.
    photo.size = Some((4032, 3024));
    for &format in Format::all_for(Kind::Picture) {
        assert!(mib(&photo, format) <= 512, "{format:?}");
    }
    // The peaks of 48 megapixels, in MiB.
    photo.size = Some((8000, 6000));
    for (format, peak) in [
        (Format::Jpg, 178),
        // One of noise.
        (Format::WebP, 757),
        (Format::Avif, 1474),
    ] {
        assert!(mib(&photo, format) >= peak, "{format:?}");
    }
    let mut clear = facts_of(dir.path(), "a.png", true);
    clear.size = Some((8000, 6000));
    for (format, peak) in [(Format::WebP, 2201), (Format::Avif, 1566)] {
        assert!(mib(&clear, format) >= peak, "{format:?}");
    }
}

#[test]
fn what_libmpv_reads_takes_what_was_measured_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_of(dir.path(), "a.png", false);
    let mut takes = |format, size: (u32, u32), transparent, sixteen| {
        facts.format = format;
        facts.size = Some(size);
        facts.transparent = Some(transparent);
        facts.sixteen = sixteen;
        memory(&facts, Format::Jpg, None, &Encoders::default()).unwrap() >> 20
    };
    let (phone, iphone, large) = ((4032, 3024), (8064, 6048), (8000, 6000));
    // The peaks measured into JPG, in MiB, and not much more.
    for (format, size, transparent, sixteen, peak) in [
        (ImageFormat::Heif, phone, false, false, 213),
        (ImageFormat::Heif, iphone, false, false, 834),
        (ImageFormat::Tiff, large, false, false, 572),
        (ImageFormat::Avif, large, false, false, 667),
        (ImageFormat::Avif, large, true, false, 928),
        (ImageFormat::Tiff, large, false, true, 1408),
        (ImageFormat::Tiff, large, true, true, 1874),
    ] {
        let taken = takes(format, size, transparent, sixteen);
        assert!(taken >= peak, "{format:?} {taken} < {peak}");
        assert!(taken <= peak * 7 / 5, "{format:?} {taken} > {peak}");
    }
    // Six phone photos in HEIC run together in a budget of 2 GiB.
    assert!(takes(ImageFormat::Heif, phone, false, false) * 6 <= 2048);
}

/// The folders of the readers that are running.
fn readers_of(cache: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(cache)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("picture-reader-"))
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn readers_are_kept_from_file_to_file_and_are_no_more_than_work_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.png");
    image::RgbImage::new(64, 64).save(&source).unwrap();
    let cache = dir.path().join("cache");
    let readers = Readers::new(None, &cache);
    let convert = |name: String| {
        let choice = Choice {
            format: Format::Jpg,
            quality: Quality::High,
            size: Default::default(),
        };
        let cancel = AtomicBool::new(false);
        let to = dir.path().join(name);
        readers
            .convert(&source, choice, &Encoders::default(), &to, &cancel, &|_| {})
            .unwrap();
    };
    convert("first".into());
    let first = readers_of(&cache);
    assert_eq!(first.len(), 1);
    for i in 0..3 {
        convert(format!("again{i}"));
    }
    assert_eq!(readers_of(&cache), first);
    std::thread::scope(|scope| {
        for worker in 0..3 {
            let convert = &convert;
            scope.spawn(move || (0..5).for_each(|i| convert(format!("{worker}-{i}"))));
        }
    });
    assert!(readers_of(&cache).len() <= 3, "{:?}", readers_of(&cache));
    readers.close();
    assert_eq!(readers_of(&cache), Vec::<String>::new());
    // One that comes later starts its own.
    convert("later".into());
    assert_eq!(readers_of(&cache).len(), 1);
    readers.close();
    assert_eq!(readers_of(&cache), Vec::<String>::new());
}

#[test]
fn a_still_webp_takes_what_was_measured_of_it_and_an_animated_one_that_of_libmpv() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_of(dir.path(), "a.png", false);
    facts.format = ImageFormat::Webp;
    facts.size = Some((8000, 6000));
    let mib = |facts: &PictureFacts| {
        memory(facts, Format::Jpg, None, &Encoders::default()).unwrap() >> 20
    };
    // The peaks into JPG, in MiB, of a file of so many bytes: lossless opaque, lossless and
    // lossy with transparency.
    for (transparent, bytes, peak) in [
        (false, 55_217_786, 430),
        (true, 76_562_882, 450),
        (true, 32_838_566, 380),
    ] {
        (facts.transparent, facts.bytes) = (Some(transparent), bytes);
        let taken = mib(&facts);
        assert!(taken >= peak && taken <= peak * 7 / 5, "{taken} for {peak}");
    }
    facts.frames = 2;
    assert!(mib(&facts) > 900);
}

/// What is held does not grow with the number of frames, and the plan knows that they all stay.
#[test]
fn an_animation_is_planned_by_its_canvas() {
    let dir = tempfile::tempdir().unwrap();
    let plan = |frames: u32| {
        let path = dir.path().join(format!("{frames}.gif"));
        let mut file = Vec::new();
        {
            let palette = [0, 0, 0, 255, 255, 255];
            let mut encoder = gif::Encoder::new(&mut file, 800, 600, &palette).unwrap();
            for _ in 0..frames {
                encoder
                    .write_frame(&gif::Frame {
                        width: 1,
                        height: 1,
                        buffer: vec![1].into(),
                        ..Default::default()
                    })
                    .unwrap();
            }
        }
        fs::write(&path, file).unwrap();
        let facts = export::picture_facts(&path).unwrap();
        assert_eq!(facts.frames, frames);
        let choice = Choice {
            format: Format::WebP,
            quality: Quality::Medium,
            size: Default::default(),
        };
        match plan_picture(&facts, choice, &Encoders::default()) {
            Plan::Work(Work {
                lost,
                seconds,
                task: Task::Picture { memory, .. },
                ..
            }) => {
                assert!(!lost.contains(&Loss::Animation));
                assert_eq!(seconds, Some(1.0));
                memory.unwrap()
            }
            other => panic!("{other:?}"),
        }
    };
    let two = plan(2);
    assert_eq!(plan(2000), two);
    assert!(two < 64 << 20, "{two}");
}

fn planned_at(facts: &PictureFacts, format: Format, size: Size) -> Plan {
    let choice = Choice {
        format,
        quality: Quality::High,
        size,
    };
    plan_picture(facts, choice, &Encoders::default())
}

#[test]
fn a_picture_over_the_size_is_made_again_and_one_within_it_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let mut jpg = facts_of(dir.path(), "a.jpg", false);
    let skipped = Plan::Skip(Skip::SameFormat);
    for (size, over) in [
        ((4032, 3024), true),
        ((3024, 4032), true),
        ((800, 600), false),
    ] {
        jpg.size = Some(size);
        let plan = planned_at(&jpg, Format::Jpg, Size::FullHd);
        assert_eq!(matches!(plan, Plan::Work(_)), over, "{size:?}");
        assert_eq!(plan == skipped, !over, "{size:?}");
    }
    // Lossless too, where the quality says nothing.
    let mut png = facts_of(dir.path(), "a.png", false);
    png.size = Some((4032, 3024));
    assert!(matches!(
        planned_at(&png, Format::Png, Size::Hd),
        Plan::Work(_)
    ));
    assert_eq!(planned_at(&png, Format::Png, Size::Original), skipped);
    // Not known until it is decoded, it is not passed over.
    png.size = None;
    assert!(matches!(
        planned_at(&png, Format::Png, Size::Hd),
        Plan::Work(_)
    ));
    assert_eq!(planned_at(&png, Format::Png, Size::Original), skipped);
}

#[test]
fn the_limits_of_a_format_and_the_memory_are_those_of_the_new_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_of(dir.path(), "a.png", false);
    facts.size = Some((20_000, 1000));
    assert_eq!(
        planned_at(&facts, Format::WebP, Size::Original),
        Plan::Refuse(Refusal::TooLarge)
    );
    assert!(matches!(
        planned_at(&facts, Format::WebP, Size::FullHd),
        Plan::Work(_)
    ));
    // Uncompressed: the bytes of the new pixels.
    facts.size = Some((4000, 3000));
    let Plan::Work(work) = planned_at(&facts, Format::Bmp, Size::Custom(800)) else {
        panic!("not planned");
    };
    assert_eq!(work.bytes, Some(800 * 600 * 3));
    // Read at its own size, written at the new one.
    facts.size = Some((8000, 6000));
    let takes = |smaller| memory(&facts, Format::WebP, smaller, &Encoders::default()).unwrap();
    let (whole, small) = (takes(None), takes(Some((1920, 1440))));
    assert!(small < whole, "{small} and {whole}");
    let (pixels, new) = (8000 * 6000u64, 1920 * 1440u64);
    let filter = export::shrink_memory((8000, 6000), (1920, 1440));
    assert!(filter > 1 << 20 && filter < 4 << 20, "{filter}");
    assert!(small >= (pixels + new) * 3, "{small}");
}

#[test]
fn an_animation_over_the_size_is_made_again_and_holds_both_canvases() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_of(dir.path(), "a.gif", false);
    facts.frames = 3;
    facts.size = Some((4000, 3000));
    let held = |format, size| match planned_at(&facts, format, size) {
        Plan::Work(Work {
            task: Task::Picture { memory, .. },
            seconds,
            bytes,
            ..
        }) => {
            assert_eq!((seconds, bytes), (Some(1.0), None));
            memory.unwrap()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(
        planned_at(&facts, Format::Gif, Size::Original),
        Plan::Skip(Skip::SameFormat)
    );
    let (small, whole) = (
        held(Format::Gif, Size::Hd),
        held(Format::WebP, Size::Original),
    );
    assert!(small < whole, "{small} and {whole}");
    let (pixels, new) = (4000 * 3000u64, 1280 * 960u64);
    let filter = export::shrink_memory((4000, 3000), (1280, 960));
    // The canvas drawn on and two more of the source; two frames, what is shown and the frame
    // being filtered of the new size.
    assert!(small >= pixels * 12 + new * 16 + filter, "{small}");
    assert!(held(Format::WebP, Size::Hd) < whole);
    // A format of 16383 takes it once it is small enough.
    facts.size = Some((20_000, 1000));
    assert!(matches!(
        planned_at(&facts, Format::WebP, Size::Hd),
        Plan::Work(_)
    ));
    // Within the size it is as before.
    facts.size = Some((800, 600));
    assert_eq!(
        planned_at(&facts, Format::Gif, Size::Hd),
        Plan::Skip(Skip::SameFormat)
    );
    assert_eq!(
        planned_at(&facts, Format::Gif, Size::Original),
        Plan::Skip(Skip::SameFormat)
    );
}
