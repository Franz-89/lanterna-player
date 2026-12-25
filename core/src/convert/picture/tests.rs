use std::fs;
use std::path::Path;

use super::*;
use crate::convert::{Capabilities, Quality};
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
    };
    let to = dir.join("made");
    readers
        .convert(&source, choice, &Encoders::default(), &to, &cancel)
        .unwrap();
    fs::rename(to, &path).unwrap();
    picture_facts(&path).unwrap()
}

fn planned(facts: &PictureFacts, format: Format, quality: Quality) -> Plan {
    plan_picture(facts, Choice { format, quality }, &Encoders::default())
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
    };
    for _ in 0..2 {
        let done = readers.convert(
            &dir.path().join("gone.png"),
            choice,
            &Encoders::default(),
            &dir.path().join("out.jpg"),
            &cancel,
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
    let mib = |facts: &PictureFacts, format| memory(facts, format, &svt).unwrap() >> 20;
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
        (Format::WebP, 356),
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
