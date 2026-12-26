use super::*;

/// What `ffmpeg` prints of a TS that starts at ten hours, with a second track half a second late.
const TS: &str = "Input #0, mpegts, from 'file:film.ts':
  Duration: 00:00:03.40, start: 36001.400000, bitrate: 191 kb/s
  Program 1
  Stream #0:0[0x100]: Video: h264 (Main), yuv420p, 64x48, start 36001.400000
  Stream #0:1[0x101](ita): Audio: aac (LC), 48000 Hz, stereo, fltp, 132 kb/s, start 36001.878667
  Stream #0:10[0x10a]: Audio: aac (LC), 48000 Hz, stereo, fltp, 132 kb/s, start 36003.400000
";

fn seconds(header: &str, stream: i64) -> f64 {
    late(header, stream).as_secs_f64()
}

#[test]
fn the_delay_is_counted_from_the_start_of_the_file() {
    assert!((seconds(TS, 1) - 0.478667).abs() < 1e-6);
    assert!((seconds(TS, 10) - 2.0).abs() < 1e-6);
    assert_eq!(seconds(TS, 0), 0.0);
    assert_eq!(seconds(TS, 2), 0.0, "no such stream");
}

#[test]
fn only_a_delay_worth_filling_counts() {
    let header = |file: &str, stream: &str| {
        format!(
            "  Duration: 00:00:10.00{file}, bitrate: 1 kb/s\n  Stream #0:1: Audio: aac{stream}\n"
        )
    };
    let of = |file, stream| seconds(&header(file, stream), 1);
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
    // Of a file that does not say how long it is, an hour.
    let unsaid = |start: &str| {
        let of_it = header(", start: 0.000000", start);
        seconds(&of_it.replace("00:00:10.00", "N/A"), 1)
    };
    assert_eq!(unsaid(", start 7200.000000"), 0.0);
    assert_eq!(unsaid(", start 1800.000000"), 1800.0);
}

#[test]
fn a_length_is_read_in_hours_minutes_and_seconds() {
    let of = |said: &str| length(&format!("Input #0\n  Duration: {said}, start: 1.4\n"));
    assert_eq!(of("01:02:03.50"), Some(3723.5));
    assert_eq!(of("N/A"), None);
    assert_eq!(length("Input #0\n"), None);
}

#[test]
fn a_start_printed_for_a_stream_not_yet_read_says_nothing() {
    let header = "  Duration: 00:00:11.00, start: 1.400000, bitrate: 1 kb/s
  Stream #0:1[0x101]: Audio: aac, 0 channels, start 1.400000
  Stream #0:2[0x102]: Audio: aac, 0 channels
";
    assert_eq!(seconds(header, 1), 0.0);
    assert_eq!(seconds(header, 2), 0.0);
}

#[test]
fn samples_of_16_bits_are_told_from_those_that_may_be_wider() {
    let of = |shape: &str| {
        let header = format!("  Stream #0:1: Audio: alac, 48000 Hz, stereo{shape}\n");
        up_to_16_bits(&header, 1)
    };
    assert!(of(", s16p, 1536 kb/s"));
    assert!(of(", s16"));
    assert!(of(", u8 (default)"));
    assert!(!of(", s32p (24 bit), 2304 kb/s"));
    assert!(!of(", fltp"));
    // Of one that cannot be decoded.
    assert!(!of(", 1536 kb/s"));
}

#[test]
fn samples_wider_than_24_bits_are_told() {
    let of = |shape: &str| {
        let header = format!("  Stream #0:1: Audio: flac, 48000 Hz, stereo, {shape}\n");
        over_24_bits(&header, 1)
    };
    assert!(of("s32"));
    assert!(of("s32, start 0.500000"));
    assert!(!of("s32 (24 bit), start 0.500000"));
    assert!(!of("s16"));
}
