use super::*;
use lanterna_core::Projection;
use std::time::Instant;

fn info(path: &str, preview: bool, missing_twin: bool) -> lanterna_core::MediaInfo {
    lanterna_core::MediaInfo {
        path: path.into(),
        duration: 3.0,
        title: None,
        kind: lanterna_core::MediaKind::Video,
        artist: None,
        album: None,
        video_width: 1920,
        video_height: 960,
        video_rotation: 0,
        tracks: Vec::new(),
        chapters: Vec::new(),
        resume_position: None,
        projection: Projection::flat(),
        insta360_missing_twin: missing_twin,
        insta360_missing_lens: false,
        insta360_preview: preview,
        loaded_at: Instant::now(),
    }
}

#[test]
fn the_notice_names_the_missing_file_of_a_pair_or_tells_of_the_preview() {
    let pair = "/clips/VID_20250901_103740_00_015.insv";
    assert_eq!(insta360_notice(&info(pair, false, false)), None);
    assert_eq!(
        insta360_notice(&info(pair, false, true)),
        Some((
            Key::OsdInsta360MissingTwin,
            Some("VID_20250901_103740_10_015.insv".into())
        ))
    );
    assert_eq!(
        insta360_notice(&info(pair, true, true)),
        Some((Key::OsdInsta360Preview, None))
    );
    // No pair name to give: nothing is said.
    assert_eq!(
        insta360_notice(&info("/clips/holiday.insv", false, true)),
        None
    );
    // One file whose second lens cannot be used; the missing file of a pair is told first.
    let mut lens = info("/clips/VID_20250901_103740_00_016.insv", false, false);
    lens.insta360_missing_lens = true;
    assert_eq!(
        insta360_notice(&lens),
        Some((Key::OsdInsta360MissingLens, None))
    );
    lens.insta360_missing_twin = true;
    assert_eq!(
        insta360_notice(&lens),
        Some((
            Key::OsdInsta360MissingTwin,
            Some("VID_20250901_103740_10_016.insv".into())
        ))
    );
}
