//! Per-file mpv `loadfile` options for still and animated images.

use super::format::ImageFormat;
use super::sniff::Sniffed;

/// Shortest single-pass duration (seconds) for which an animation gets a timeline and seeking.
pub const TIMELINE_MIN_SECS: f64 = 10.0;

/// `panscan` and the aspect are session choices made for videos: they would falsify the zoom.
const COMMON_OPTIONS: &str = "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,\
panscan=0,video-aspect-override=no";

/// What keeps a still on screen, and reports one that cannot be decoded.
pub const STILL_OPTIONS: [(&str, &str); 3] = [
    ("image-display-duration", "inf"),
    ("keep-open", "no"),
    ("loop-file", "no"),
];

/// What a still needs so that the refresh seek of a turn (`video-rotate`) leaves its picture on
/// screen. The demuxer FFmpeg picks for a JPEG with an index of pictures (`jpeg_mpf`: phones, Ultra
/// HDR, many cameras) cannot seek: mpv's seek ends in "Operation not permitted", playback finishes
/// and the window goes black. `jpeg_pipe` reads the same files and seeks.
fn seek_options(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Jpeg => Some("demuxer-lavf-format=jpeg_pipe"),
        _ => None,
    }
}

/// Whether an image gets a seekable timeline in the UI and state snapshots.
pub fn has_timeline(sniffed: &Sniffed) -> bool {
    sniffed.animated && sniffed.duration.is_some_and(|d| d >= TIMELINE_MIN_SECS)
}

fn loop_file_option(loop_count: Option<u32>) -> String {
    match loop_count {
        None | Some(0) => "inf".to_string(),
        Some(1) => "no".to_string(),
        Some(n) => (n - 1).to_string(),
    }
}

/// Per-file mpv options passed to `loadfile` for an image.
pub fn load_options(sniffed: &Sniffed) -> String {
    if !sniffed.animated {
        let options = STILL_OPTIONS
            .iter()
            .fold(COMMON_OPTIONS.to_string(), |all, (name, value)| {
                format!("{all},{name}={value}")
            });
        return match seek_options(sniffed.format) {
            Some(more) => format!("{options},{more}"),
            None => options,
        };
    }
    if has_timeline(sniffed) {
        let loop_val = loop_file_option(sniffed.loop_count);
        return format!(
            "{COMMON_OPTIONS},keep-open=yes,loop-file={loop_val},cache=yes,demuxer-seekable-cache=yes,force-seekable=yes"
        );
    }
    if sniffed.format == ImageFormat::Avif {
        let loop_val = loop_file_option(sniffed.loop_count);
        return format!("{COMMON_OPTIONS},keep-open=yes,loop-file={loop_val}");
    }
    format!("{COMMON_OPTIONS},keep-open=yes,demuxer-lavf-o=ignore_loop=0,loop-file=no")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sniffed(
        format: ImageFormat,
        animated: bool,
        loop_count: Option<u32>,
        duration: Option<f64>,
    ) -> Sniffed {
        Sniffed {
            format,
            animated,
            frame_count: animated.then_some(4),
            loop_count,
            duration,
            orientation: 1,
            tiled: false,
        }
    }

    #[test]
    fn still_image_uses_infinite_display_and_no_keep_open() {
        let s = sniffed(ImageFormat::Png, false, None, None);
        assert!(!has_timeline(&s));
        assert_eq!(
            load_options(&s),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,image-display-duration=inf,keep-open=no,loop-file=no"
        );
    }

    #[test]
    fn a_jpeg_is_read_by_the_demuxer_that_can_seek() {
        let jpeg = load_options(&sniffed(ImageFormat::Jpeg, false, None, None));
        assert!(
            jpeg.ends_with(",loop-file=no,demuxer-lavf-format=jpeg_pipe"),
            "{jpeg}"
        );
    }

    #[test]
    fn short_or_unknown_gif_apng_webp_use_demuxer_loop() {
        for (fmt, dur) in [
            (ImageFormat::Gif, Some(2.5)),
            (ImageFormat::Png, Some(9.99)),
            (ImageFormat::Webp, None),
        ] {
            let s = sniffed(fmt, true, Some(0), dur);
            assert!(!has_timeline(&s));
            assert_eq!(
                load_options(&s),
                "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,demuxer-lavf-o=ignore_loop=0,loop-file=no"
            );
        }
    }

    #[test]
    fn animated_avif_uses_loop_file_with_count() {
        let inf = sniffed(ImageFormat::Avif, true, None, None);
        assert!(!has_timeline(&inf));
        assert_eq!(
            load_options(&inf),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,loop-file=inf"
        );
        let finite = sniffed(ImageFormat::Avif, true, Some(3), None);
        assert_eq!(
            load_options(&finite),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,loop-file=2"
        );
        let once = sniffed(ImageFormat::Avif, true, Some(1), None);
        assert_eq!(
            load_options(&once),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,loop-file=no"
        );
    }

    #[test]
    fn long_animation_enables_timeline_and_seekable_cache() {
        let inf = sniffed(ImageFormat::Gif, true, Some(0), Some(10.0));
        assert!(has_timeline(&inf));
        assert_eq!(
            load_options(&inf),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,loop-file=inf,cache=yes,demuxer-seekable-cache=yes,force-seekable=yes"
        );
        let three = sniffed(ImageFormat::Webp, true, Some(3), Some(15.5));
        assert!(has_timeline(&three));
        assert_eq!(
            load_options(&three),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,loop-file=2,cache=yes,demuxer-seekable-cache=yes,force-seekable=yes"
        );
        let once = sniffed(ImageFormat::Png, true, Some(1), Some(12.0));
        assert!(has_timeline(&once));
        assert_eq!(
            load_options(&once),
            "hwdec=no,sub-auto=no,audio-file-auto=no,cover-art-auto=no,speed=1,panscan=0,video-aspect-override=no,keep-open=yes,loop-file=no,cache=yes,demuxer-seekable-cache=yes,force-seekable=yes"
        );
    }
}
