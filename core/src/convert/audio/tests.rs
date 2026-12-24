use std::ffi::OsString;

use super::*;
use crate::convert::Quality;

fn track(codec_name: &str, rate: u32, depth: u8) -> AudioFacts {
    AudioFacts {
        ff_index: 0,
        codec_name: codec_name.into(),
        sample_rate: rate,
        depth,
        language: None,
        title: None,
    }
}

/// The arguments for a track, joined by spaces.
fn args(
    format: Format,
    quality: Quality,
    codec: AudioCodec,
    codec_name: &str,
    channels: u8,
    rate: u32,
    depth: u8,
) -> (String, Sound) {
    let choice = Choice { format, quality };
    let sound = sound_args(
        &track(codec_name, rate, depth),
        &codec,
        channels,
        choice,
        format,
    );
    let text: Vec<_> = sound.args.iter().map(|a| a.to_string_lossy()).collect();
    (text.join(" "), sound)
}

/// A 16-bit track at High quality, lossless and copied into no format.
fn lossless(format: Format, channels: u8, rate: u32) -> (String, Sound) {
    let codec = AudioCodec::Other("wavpack".into());
    args(format, Quality::High, codec, "wavpack", channels, rate, 16)
}

#[test]
fn each_format_has_its_encoder_and_muxer() {
    use Format::*;
    let rows: [(Format, [&str; 3], &str); 8] = [
        (
            Mp3,
            [
                "-c:a libmp3lame -q:a 0",
                "-c:a libmp3lame -q:a 2",
                "-c:a libmp3lame -q:a 5",
            ],
            "-id3v2_version 3 -f mp3",
        ),
        (
            M4a,
            [
                "-c:a aac -b:a 256k",
                "-c:a aac -b:a 192k",
                "-c:a aac -b:a 128k",
            ],
            "-movflags +faststart -f ipod",
        ),
        (
            Opus,
            [
                "-c:a libopus -b:a 192k -ar 48000",
                "-c:a libopus -b:a 128k -ar 48000",
                "-c:a libopus -b:a 80k -ar 48000",
            ],
            "-f opus",
        ),
        (
            Ogg,
            [
                "-c:a libvorbis -q:a 8",
                "-c:a libvorbis -q:a 6",
                "-c:a libvorbis -q:a 3",
            ],
            "-f ogg",
        ),
        (
            Flac,
            ["-c:a flac -compression_level 5 -sample_fmt s16"; 3],
            "-f flac",
        ),
        (
            Alac,
            ["-c:a alac -sample_fmt s16p"; 3],
            "-movflags +faststart -f ipod",
        ),
        (Wav, ["-c:a pcm_s16le"; 3], "-rf64 auto -f wav"),
        (Aiff, ["-c:a pcm_s16be"; 3], "-write_id3v2 1 -f aiff"),
    ];
    let qualities = [Quality::High, Quality::Medium, Quality::Small];
    for (format, expected, muxer) in rows {
        for (quality, expected) in qualities.into_iter().zip(expected) {
            // WMA is copied into none of them.
            let (got, sound) = args(format, quality, AudioCodec::Wma, "wmav2", 2, 44_100, 16);
            assert_eq!(got, expected, "{format:?} {quality:?}");
            assert!(!sound.copied);
        }
        let muxer_args: Vec<_> = muxer_args(format).to_vec();
        assert_eq!(muxer_args.join(" "), muxer, "{format:?}");
    }
}

#[test]
fn a_format_that_fits_is_copied_at_high_only() {
    use Format::*;
    let other = |name: &str| AudioCodec::Other(name.into());
    let lossy = [
        (Mp3, AudioCodec::Mp3, "mp3"),
        (M4a, AudioCodec::Aac, "aac"),
        (Opus, AudioCodec::Opus, "opus"),
        (Ogg, AudioCodec::Vorbis, "vorbis"),
    ];
    for (format, codec, name) in lossy {
        for quality in [Quality::High, Quality::Medium, Quality::Small] {
            let (got, sound) = args(format, quality, codec.clone(), name, 2, 48_000, 16);
            let copy = quality == Quality::High;
            assert_eq!(sound.copied, copy, "{format:?} {quality:?}");
            assert_eq!(got == "-c:a copy", copy, "{format:?} {quality:?}: {got}");
        }
    }
    // Lossless formats have no quality: whatever is saved for them, the samples are copied.
    let lossless = [
        (Flac, AudioCodec::Flac, "flac", 16),
        (Alac, other("alac"), "alac", 24),
        (Wav, AudioCodec::Pcm, "pcm_s16le", 16),
        (Wav, AudioCodec::Pcm, "pcm_s24le", 24),
        (Aiff, AudioCodec::Pcm, "pcm_s16be", 16),
        (Aiff, AudioCodec::Pcm, "pcm_s24be", 24),
    ];
    for (format, codec, name, depth) in lossless {
        let (got, sound) = args(format, Quality::Small, codec, name, 2, 48_000, depth);
        assert_eq!(got, "-c:a copy", "{format:?} {name}");
        assert!(sound.copied);
    }
    // PCM of another kind is written again.
    for (format, name, encoder) in [
        (Wav, "pcm_s16be", "pcm_s16le"),
        (Wav, "pcm_f32le", "pcm_s24le"),
        (Aiff, "pcm_s16le", "pcm_s16be"),
        (Aiff, "pcm_s32be", "pcm_s24be"),
    ] {
        let depth = if name.ends_with("16be") || name.ends_with("16le") {
            16
        } else {
            24
        };
        let (got, _) = args(
            format,
            Quality::High,
            AudioCodec::Pcm,
            name,
            2,
            48_000,
            depth,
        );
        assert_eq!(got, format!("-c:a {encoder}"), "{format:?} {name}");
    }
}

#[test]
fn five_channels_become_two_in_mp3_and_it_is_said() {
    let (got, sound) = lossless(Format::Mp3, 6, 48_000);
    assert_eq!(got, "-c:a libmp3lame -q:a 0 -ac 2");
    assert_eq!(sound.lost, [Loss::Channels]);
    let (got, sound) = lossless(Format::Mp3, 1, 48_000);
    assert_eq!(got, "-c:a libmp3lame -q:a 0");
    assert_eq!(sound.lost, []);
}

#[test]
fn bitrates_follow_the_channels() {
    for (channels, aac, opus) in [(1, "128k", "96k"), (6, "768k", "576k")] {
        let (got, sound) = lossless(Format::M4a, channels, 48_000);
        assert_eq!(got, format!("-c:a aac -b:a {aac}"));
        assert_eq!(sound.lost, []);
        let (got, _) = lossless(Format::Opus, channels, 48_000);
        assert!(
            got.starts_with(&format!("-c:a libopus -b:a {opus}")),
            "{got}"
        );
    }
}

/// `libopus` takes only its own layouts, and ALAC would drop channels of one it lacks.
#[test]
fn layouts_are_set_where_the_encoder_would_fail_or_drop_channels() {
    for (channels, opus, alac) in [
        (3, "3.0", "3.0"),
        (4, "quad", "4.0"),
        (6, "5.1", "5.1"),
        (8, "7.1", "7.1(wide)"),
    ] {
        let (got, _) = lossless(Format::Opus, channels, 48_000);
        assert!(
            got.ends_with(&format!("-filter:a aformat=channel_layouts={opus}")),
            "{got}"
        );
        let (got, _) = lossless(Format::Alac, channels, 48_000);
        assert!(
            got.ends_with(&format!("-filter:a aformat=channel_layouts={alac}")),
            "{got}"
        );
    }
}

#[test]
fn more_than_eight_channels_become_eight_where_the_format_stops_there() {
    for format in [Format::M4a, Format::Opus, Format::Flac, Format::Alac] {
        let (got, sound) = lossless(format, 10, 48_000);
        assert!(got.contains(" -ac 8"), "{format:?}: {got}");
        assert_eq!(sound.lost, [Loss::Channels], "{format:?}");
    }
    for format in [Format::Ogg, Format::Wav, Format::Aiff] {
        let (got, sound) = lossless(format, 10, 48_000);
        assert!(!got.contains("-ac "), "{format:?}: {got}");
        assert_eq!(sound.lost, [], "{format:?}");
    }
}

#[test]
fn high_sample_rates_are_lowered_only_where_needed() {
    use Format::*;
    // Source, then the rate asked of MP3, M4A, Opus and OGG; `None` when it stays.
    let rows: [(u32, [Option<u32>; 4]); 9] = [
        (4_000, [Some(8_000), Some(7_350), Some(48_000), None]),
        (8_000, [None, None, Some(48_000), None]),
        (37_800, [Some(44_100), Some(44_100), Some(48_000), None]),
        (44_100, [None, None, Some(48_000), None]),
        (48_000, [None, None, None, None]),
        (88_200, [Some(48_000), None, Some(48_000), None]),
        (96_000, [Some(48_000), None, Some(48_000), None]),
        (192_000, [Some(48_000), Some(96_000), Some(48_000), None]),
        (
            352_800,
            [Some(48_000), Some(96_000), Some(48_000), Some(192_000)],
        ),
    ];
    for (source, rates) in rows {
        for (format, rate) in [Mp3, M4a, Opus, Ogg].into_iter().zip(rates) {
            let (got, _) = lossless(format, 2, source);
            let asked = got
                .split_once("-ar ")
                .map(|(_, rest)| rest.split(' ').next().unwrap().parse().unwrap());
            assert_eq!(asked, rate, "{format:?} from {source}");
        }
        for format in [Flac, Alac, Wav, Aiff] {
            let (got, _) = lossless(format, 2, source);
            assert!(!got.contains("-ar "), "{format:?} from {source}: {got}");
        }
    }
}

/// With no rate known `ffmpeg` picks one, and Opus is 48 kHz all the same.
#[test]
fn an_unknown_rate_is_left_to_ffmpeg() {
    assert_eq!(lossless(Format::Mp3, 2, 0).0, "-c:a libmp3lame -q:a 0");
    assert!(lossless(Format::Opus, 2, 0).0.contains("-ar 48000"));
}

#[test]
fn twenty_four_bits_stay_in_lossless_formats() {
    use Format::*;
    for (format, expected) in [
        (Flac, "-c:a flac -compression_level 5 -sample_fmt s32"),
        (Alac, "-c:a alac -sample_fmt s32p"),
        (Wav, "-c:a pcm_s24le"),
        (Aiff, "-c:a pcm_s24be"),
    ] {
        let codec = AudioCodec::Other("wavpack".into());
        let (got, _) = args(format, Quality::High, codec, "wavpack", 2, 96_000, 24);
        assert_eq!(got, expected, "{format:?}");
    }
}

#[test]
fn the_rate_of_bits_follows_the_output() {
    assert_eq!(
        lossless(Format::Wav, 2, 44_100).1.bits_per_second,
        1_411_200
    );
    assert_eq!(lossless(Format::M4a, 6, 48_000).1.bits_per_second, 768_000);
    assert_eq!(lossless(Format::Flac, 2, 0).1.bits_per_second, 0);
    let five_to_two = lossless(Format::Mp3, 6, 48_000).1.bits_per_second;
    assert_eq!(
        five_to_two,
        lossless(Format::Mp3, 2, 48_000).1.bits_per_second
    );
}

#[test]
fn a_video_container_takes_the_sound_that_suits_it() {
    let choice = Choice {
        format: Format::Mp4,
        quality: Quality::Medium,
    };
    let source = track("ac3", 48_000, 16);
    for (container, encoder) in [
        (Format::Mp4, "aac"),
        (Format::Mov, "aac"),
        (Format::Mkv, "aac"),
        (Format::WebM, "libopus"),
    ] {
        let sound = sound_args(&source, &AudioCodec::Ac3, 2, choice, container);
        assert_eq!(sound.args[1], OsString::from(encoder), "{container:?}");
    }
}
