use std::ffi::OsString;
use std::time::Duration;

use super::*;
use crate::convert::{Kind, Quality};

fn track(codec_name: &str, rate: u32, depth: u8) -> AudioFacts {
    AudioFacts {
        ff_index: 0,
        codec_name: codec_name.into(),
        sample_rate: rate,
        layout: None,
        depth,
        language: None,
        title: None,
        bitrate: None,
        delay: Duration::ZERO,
        over_24_bits: false,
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
    let choice = Choice {
        format,
        quality,
        size: Default::default(),
    };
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
                "-c:a libopus -b:a 192k -ar:a 48000",
                "-c:a libopus -b:a 128k -ar:a 48000",
                "-c:a libopus -b:a 80k -ar:a 48000",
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
            ["-c:a flac -compression_level:a 5 -frame_size:a 4096 -sample_fmt:a s16"; 3],
            "-f flac",
        ),
        (
            Alac,
            ["-c:a alac -sample_fmt:a s16p"; 3],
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
    assert_eq!(got, "-c:a libmp3lame -q:a 0 -ac:a 2");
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

/// A 16-bit lossless track of `layout`, at High quality: its filter and its sound.
fn laid_out(format: Format, layout: Option<&str>, channels: u8) -> (String, Sound) {
    let mut source = track("wavpack", 48_000, 16);
    source.layout = layout.map(str::to_string);
    let choice = Choice {
        format,
        quality: Quality::High,
        size: Default::default(),
    };
    let codec = AudioCodec::Other("wavpack".into());
    let sound = sound_args(&source, &codec, channels, choice, format);
    let filter = sound
        .args
        .chunks(2)
        .find(|pair| pair[0] == "-filter:a")
        .map(|pair| pair[1].to_string_lossy().into_owned());
    (filter.unwrap_or_default(), sound)
}

/// `filter` with each channel of a `pan` given the gain it is copied with.
fn mapped(filter: &str) -> String {
    match filter.starts_with("pan=") {
        true => filter.replace("=c", "=0.999999999*c"),
        false => filter.to_string(),
    }
}

/// The target is chosen from the layout of the source, never from its number of channels.
#[test]
fn channels_go_to_their_speakers_or_are_folded_and_reported() {
    use Format::*;
    let fold = "aformat=channel_layouts=5.1";
    let as_is = "pan=5.1|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4|c5=c5";
    // The source, its channels, the format, the filter and whether channels are mixed.
    let rows = [
        ("5.1", 6, Opus, "", false),
        ("5.1(side)", 6, Opus, as_is, false),
        (
            "5.0(side)",
            5,
            Ogg,
            "pan=5.0|c0=c0|c1=c1|c2=c2|c3=c3|c4=c4",
            false,
        ),
        ("2.1", 3, Alac, "pan=5.1|c0=c0|c1=c1|c3=c2", false),
        ("quad", 4, Alac, "pan=5.1|c0=c0|c1=c1|c4=c2|c5=c3", false),
        ("3.0(back)", 3, Alac, "pan=4.0|c0=c0|c1=c1|c3=c2", false),
        ("4.0", 4, Opus, "pan=6.1|c0=c0|c1=c1|c2=c2|c4=c3", false),
        (
            "7.1(wide-side)",
            8,
            Aiff,
            "pan=7.1(wide)|c0=c0|c1=c1|c2=c2|c3=c3|c4=c6|c5=c7|c6=c4|c7=c5",
            false,
        ),
        ("7.1", 8, Alac, fold, true),
        ("7.1(wide)", 8, Opus, fold, true),
        ("octagonal", 8, Ogg, fold, true),
        ("7.1", 8, Opus, "", false),
        ("7.1(wide)", 8, Alac, "", false),
        ("2.1", 3, M4a, "", false),
        ("2.1", 3, Flac, "", false),
        ("octagonal", 8, Wav, "", false),
        // A layout this does not know.
        ("5.1.2", 8, Flac, fold, true),
        ("5.1.2", 8, Wav, "", false),
    ];
    for (layout, channels, format, filter, folded) in rows {
        let what = format!("{layout} to {format:?}");
        let (got, sound) = laid_out(format, Some(layout), channels);
        assert_eq!(got, mapped(filter), "{what}");
        assert_eq!(sound.lost == [Loss::Channels], folded, "{what}");
    }
}

#[test]
fn a_source_that_names_no_layout_has_the_usual_one() {
    // Three channels are taken for 2.1, and six for 5.1.
    let (got, _) = laid_out(Format::Opus, None, 3);
    assert_eq!(got, mapped("pan=5.1|c0=c0|c1=c1|c3=c2"));
    assert_eq!(laid_out(Format::Opus, None, 6).0, "");
    for format in [Format::M4a, Format::Opus, Format::Flac, Format::Alac] {
        let (got, sound) = laid_out(format, None, 10);
        assert_eq!(got, "aformat=channel_layouts=5.1", "{format:?}");
        assert_eq!(sound.lost, [Loss::Channels], "{format:?}");
    }
    for format in [Format::Wav, Format::Aiff] {
        let (got, sound) = laid_out(format, None, 10);
        assert_eq!((got.as_str(), sound.lost.len()), ("", 0), "{format:?}");
    }
}

#[test]
fn opus_maps_more_than_two_channels_in_the_vorbis_order() {
    let (got, _) = lossless(Format::Opus, 6, 48_000);
    assert!(got.contains("-mapping_family:a 1"), "{got}");
    let (got, _) = lossless(Format::Opus, 2, 48_000);
    assert!(!got.contains("-mapping_family"), "{got}");
}

/// A film with several tracks numbers each option without looking at it.
#[test]
fn every_option_can_be_given_a_track_number() {
    for &format in Format::all_for(crate::convert::Kind::Audio) {
        for (layout, channels) in [("2.1", 3), ("7.1", 8)] {
            let (_, sound) = laid_out(format, Some(layout), channels);
            assert_eq!(sound.args.len() % 2, 0);
            for name in sound.args.iter().step_by(2) {
                let name = name.to_string_lossy();
                assert!(
                    name.starts_with('-') && name.ends_with(":a"),
                    "{format:?}: {name}"
                );
            }
        }
    }
}

/// AAC gets no more than 3 bits a sample: from 4 on the encoder of FFmpeg 9.1 may never end.
#[test]
fn a_low_rate_lowers_the_bit_rate_of_aac() {
    for (quality, channels, rate, kilobits) in [
        (Quality::High, 1, 32_000, 96),
        (Quality::Medium, 1, 22_050, 66),
        (Quality::Medium, 1, 24_000, 72),
        (Quality::Medium, 2, 24_000, 144),
        (Quality::Small, 1, 16_000, 48),
        (Quality::Small, 1, 22_050, 64),
        (Quality::High, 2, 48_000, 256),
        (Quality::High, 6, 48_000, 768),
    ] {
        let (got, _) = args(
            Format::M4a,
            quality,
            AudioCodec::Pcm,
            "pcm_s16le",
            channels,
            rate,
            16,
        );
        let wanted = format!("-b:a {kilobits}k");
        assert!(got.contains(&wanted), "{got}, not {wanted}");
    }
}

#[test]
fn the_estimate_of_aac_follows_a_low_rate() {
    assert_eq!(lossless(Format::M4a, 1, 8_000).1.bits_per_second, 24_000);
    assert_eq!(lossless(Format::M4a, 2, 48_000).1.bits_per_second, 256_000);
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
                .split_once("-ar:a ")
                .map(|(_, rest)| rest.split(' ').next().unwrap().parse().unwrap());
            assert_eq!(asked, rate, "{format:?} from {source}");
        }
        for format in [Flac, Alac, Wav, Aiff] {
            let (got, _) = lossless(format, 2, source);
            assert!(!got.contains("-ar:a "), "{format:?} from {source}: {got}");
        }
    }
}

/// With no rate known `ffmpeg` picks one, and Opus is 48 kHz all the same.
#[test]
fn an_unknown_rate_is_left_to_ffmpeg() {
    assert_eq!(lossless(Format::Mp3, 2, 0).0, "-c:a libmp3lame -q:a 0");
    assert!(lossless(Format::Opus, 2, 0).0.contains("-ar:a 48000"));
}

#[test]
fn twenty_four_bits_stay_in_lossless_formats() {
    use Format::*;
    for (format, expected) in [
        (
            Flac,
            "-c:a flac -compression_level:a 5 -frame_size:a 4096 -sample_fmt:a s32",
        ),
        (Alac, "-c:a alac -sample_fmt:a s32p"),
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
        size: Default::default(),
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

#[test]
fn the_silence_follows_the_filter_that_places_the_channels() {
    let silence = "asetpts=PTS-STARTPTS,adelay=0.500000s:all=1";
    let half = Duration::from_millis(500);
    let mut args = Vec::new();
    delayed(&mut args, half);
    assert_eq!(args, ["-filter:a", silence]);
    let mut args = ["-filter:a", "pan=stereo"].map(OsString::from).to_vec();
    delayed(&mut args, half);
    assert_eq!(args, ["-filter:a", &format!("pan=stereo,{silence}")]);
}

#[test]
fn chapters_move_with_a_sound_that_starts_later() {
    let chapter = |start, title: &str| Chapter {
        start,
        title: Some(title.into()),
    };
    let chapters = [
        chapter(0.0, "over"),
        chapter(0.2, "begun"),
        chapter(60.0, "whole"),
    ];
    assert_eq!(
        earlier(&chapters, Duration::from_millis(500)),
        [chapter(0.0, "begun"), chapter(59.5, "whole")]
    );
}

#[test]
fn only_an_aiff_has_a_size_it_cannot_pass() {
    let most = u64::from(u32::MAX);
    assert!(!past_limit(Format::Aiff, most));
    assert!(past_limit(Format::Aiff, most + 1));
    for &format in Format::all_for(Kind::Audio) {
        if format != Format::Aiff {
            assert!(!past_limit(format, most + 1), "{format:?}");
        }
    }
}
