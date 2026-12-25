use super::*;

/// What `ffmpeg` prints of a TS that starts at ten hours, with a second track half a second late.
const TS: &str = "Input #0, mpegts, from 'file:film.ts':
  Duration: 00:00:03.40, start: 36001.400000, bitrate: 191 kb/s
  Program 1
  Stream #0:0[0x100]: Video: h264 (Main), yuv420p, 64x48, start 36001.400000
  Stream #0:1[0x101](ita): Audio: aac (LC), 48000 Hz, stereo, fltp, 132 kb/s, start 36001.878667
  Stream #0:10[0x10a]: Audio: aac (LC), 48000 Hz, stereo, fltp, 132 kb/s, start 36003.400000
";

fn seconds(header: &str, stream: i64, duration: Option<f64>) -> f64 {
    late(header, stream, duration).as_secs_f64()
}

#[test]
fn the_delay_is_counted_from_the_start_of_the_file() {
    assert!((seconds(TS, 1, Some(3.4)) - 0.478667).abs() < 1e-6);
    assert!((seconds(TS, 10, Some(3.4)) - 2.0).abs() < 1e-6);
    assert_eq!(seconds(TS, 0, Some(3.4)), 0.0);
    assert_eq!(seconds(TS, 2, Some(3.4)), 0.0, "no such stream");
}

#[test]
fn only_a_delay_worth_filling_counts() {
    let header = |file: &str, stream: &str| {
        format!(
            "  Duration: 00:00:10.00{file}, bitrate: 1 kb/s\n  Stream #0:1: Audio: aac{stream}\n"
        )
    };
    let of = |file, stream| seconds(&header(file, stream), 1, Some(10.0));
    // The priming of an encoder, and a sound that begins before the picture.
    assert_eq!(of(", start: 0.000000", ", start 0.020000"), 0.0);
    assert_eq!(of(", start: 1.000000", ", start 0.500000"), 0.0);
    assert_eq!(of(", start: 0.000000", ", start -0.021333"), 0.0);
    assert!(of(", start: 0.000000", ", start 0.021000") > 0.0);
    // A start of zero is not printed.
    assert!((of(", start: -0.500000", "") - 0.5).abs() < 1e-6);
    assert_eq!(of("", ""), 0.0);
    // Times that jump within the file say nothing.
    assert_eq!(of(", start: 0.000000", ", start 95443.000000"), 0.0);
    let unsaid = header(", start: 0.000000", ", start 7200.000000");
    assert_eq!(seconds(&unsaid, 1, None), 0.0);
}
