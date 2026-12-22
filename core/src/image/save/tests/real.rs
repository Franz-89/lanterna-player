//! Real camera files (`LANTERNA_RAW_SAMPLES` is a folder of them). Ignored: they develop pictures.
//!
//! `cargo test -p lanterna-core --release --lib image::save::tests::real -- --ignored --nocapture`

use std::time::Instant;

use super::common::*;
use super::save::copy;
use crate::image::edit::Adjustments;
use crate::image::meta;

#[test]
#[ignore = "needs LANTERNA_RAW_SAMPLES"]
fn camera_files_keep_their_shooting_data_in_the_saved_jpeg() {
    let Some(source) = std::env::var_os("LANTERNA_RAW_SAMPLES").map(std::path::PathBuf::from)
    else {
        eprintln!("SKIPPED: LANTERNA_RAW_SAMPLES");
        return;
    };
    let dir = folder();
    let mut checked = 0;
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        let from = entry.path();
        let named = entry.file_name().to_string_lossy().into_owned();
        if !from.is_file() || named.ends_with(".md") || named.ends_with(".jpg") {
            continue;
        }
        let to = dir.path().join(&named);
        std::fs::copy(&from, &to).unwrap();
        let before = meta::read(&to).exif;
        let began = Instant::now();
        let saved = copy(&to, &Adjustments::default());
        let after = meta::read(&saved.path).exif;
        println!(
            "{named:<34} {:>6} ms make {:?} model {:?} iso {:?} f {:?} taken {} gps {} dropped {:?}",
            began.elapsed().as_millis(),
            after.make,
            after.model,
            after.iso,
            after.f_number,
            after.taken.is_some(),
            after.has_gps,
            saved.dropped
        );
        // Everything the viewer shows about the camera file is in the saved picture.
        assert_eq!(before.make, after.make, "{named}");
        assert_eq!(before.model, after.model, "{named}");
        // The time zone offset of a CR3 lives in another block than its date, which the viewer's
        // reader does not join and the saved block does.
        let stamp = |t: Option<meta::Taken>| {
            t.map(|t| (t.year, t.month, t.day, t.hour, t.minute, t.second))
        };
        assert_eq!(stamp(before.taken), stamp(after.taken), "{named}");
        assert_eq!(before.iso, after.iso, "{named}");
        assert_eq!(before.exposure_secs, after.exposure_secs, "{named}");
        assert_eq!(before.f_number, after.f_number, "{named}");
        assert_eq!(before.focal_mm, after.focal_mm, "{named}");
        assert_eq!(before.lens, after.lens, "{named}");
        assert_eq!(before.has_gps, after.has_gps, "{named}");
        assert!(saved.dropped.is_empty(), "{named}: {:?}", saved.dropped);
        checked += 1;
    }
    assert!(checked > 0, "no camera file in the folder");
}
