use std::ffi::OsStr;

use super::*;
use crate::media::formats::MediaKind;

const KINDS: [Kind; 3] = [Kind::Audio, Kind::Picture, Kind::Video];

const ENCODERS: &str = "\
Encoders:
 V..... = Video
 A..... = Audio
 ------
 V....D h264_amf             AMD AMF H.264 Encoder (codec h264)
 A....D aac                  AAC (Advanced Audio Coding)
 A....D pcm_s16le            PCM signed 16-bit little-endian
 A....D pcm_s24le            PCM signed 24-bit little-endian
";

const MUXERS: &str = "\
Formats:
 D.. = Demuxing supported
 .E. = Muxing supported
 ..d = Is a device
 ---
  E  mp4             MP4 (MPEG-4 Part 14)
  E  wav             WAV / WAVE (Waveform Audio)
";

#[test]
fn every_id_comes_back() {
    for kind in KINDS {
        for &format in Format::all_for(kind) {
            assert_eq!(Format::from_id(format.id()), Some(format), "{format:?}");
        }
    }
    assert_eq!(Format::from_id("exe"), None);
    assert_eq!(Format::from_id("MP3"), None);
}

#[test]
fn video_offers_the_audio_formats_last() {
    use Format::*;
    let audio = [Mp3, M4a, Flac, Alac, Opus, Ogg, Wav, Aiff];
    assert_eq!(Format::all_for(Kind::Audio), audio);
    assert_eq!(
        Format::all_for(Kind::Picture),
        [Jpg, Png, WebP, Avif, Tiff, Bmp, Gif, Tga, Qoi]
    );
    let video = Format::all_for(Kind::Video);
    assert_eq!(video[..5], [Mp4, Mkv, Mov, WebM, Gif]);
    assert_eq!(video[5..], audio);
}

#[test]
fn alac_and_m4a_share_the_extension() {
    assert_eq!(Format::Alac.extension(), "m4a");
    assert_eq!(Format::M4a.extension(), "m4a");
    assert_ne!(Format::Alac.id(), Format::M4a.id());
    assert_eq!(Format::M4a.label(), "M4A (AAC)");
    assert_eq!(Format::Alac.label(), "ALAC");
}

#[test]
fn lossless_formats_hide_the_quality() {
    use Format::*;
    let lossless = [Flac, Alac, Wav, Aiff, Png, Tiff, Bmp, Tga, Qoi];
    for kind in KINDS {
        for &format in Format::all_for(kind) {
            assert_eq!(format.lossless(), lossless.contains(&format), "{format:?}");
        }
    }
}

#[test]
fn a_gif_has_no_quality_to_choose() {
    assert!(!Format::Gif.has_quality(Kind::Video));
    assert!(!Format::Gif.has_quality(Kind::Picture));
    assert!(Format::Mp4.has_quality(Kind::Video));
}

#[test]
fn the_first_choices_are_mp3_jpg_and_mp4_at_high_quality() {
    let high = |format| Choice {
        format,
        quality: Quality::High,
    };
    let choices = Choices::default();
    assert_eq!(choices.audio, high(Format::Mp3));
    assert_eq!(choices.picture, high(Format::Jpg));
    assert_eq!(choices.video, high(Format::Mp4));
}

#[test]
fn a_format_is_offered_with_its_encoder_and_muxer() {
    let caps = Capabilities::from_lists(ENCODERS, MUXERS);
    assert_eq!(caps.formats(Kind::Audio), [Format::Wav]);
    // Core writes pictures, once `ffmpeg` has answered.
    assert_eq!(caps.formats(Kind::Picture), Format::all_for(Kind::Picture));
    let silent = Capabilities::from_lists("", "");
    assert_eq!(silent.formats(Kind::Picture), []);
    // The pictures of a video, and its sound alone.
    assert_eq!(caps.formats(Kind::Video), [Format::Mp4, Format::Wav]);
}

#[test]
fn a_video_format_is_offered_with_what_it_takes() {
    use Format::*;
    let encoders = [
        " A....D aac x",
        " A....D libopus x",
        " V....D libsvtav1 x",
        " V....D gif x",
    ];
    let muxers = "  E  mp4 x\n  E  matroska x\n  E  mov x\n  E  webm x\n  E  gif x\n";
    let offered = |encoders: &[&str], muxers: &str| {
        Capabilities::from_lists(&encoders.join("\n"), muxers).formats(Kind::Video)
    };
    assert_eq!(offered(&encoders, muxers), [Mp4, Mkv, Mov, WebM, Gif]);
    // A WebM holds Opus, and AV1 where nothing can be copied.
    for gone in ["libopus", "libsvtav1"] {
        let left: Vec<&str> = encoders
            .iter()
            .copied()
            .filter(|e| !e.contains(gone))
            .collect();
        assert_eq!(offered(&left, muxers), [Mp4, Mkv, Mov, Gif], "{gone}");
    }
    let without_aac: Vec<&str> = encoders[1..].to_vec();
    assert_eq!(offered(&without_aac, muxers), [WebM, Gif]);
    assert_eq!(offered(&encoders, "  E  matroska x\n"), [Mkv]);
}

#[test]
fn a_missing_encoder_hides_its_format() {
    let without = ENCODERS.replace("pcm_s16le", "pcm_s8");
    let caps = Capabilities::from_lists(&without, MUXERS);
    assert_eq!(caps.formats(Kind::Audio), []);
}

#[test]
fn a_missing_muxer_hides_its_format() {
    let without = MUXERS.replace(" wav ", " w64 ");
    let caps = Capabilities::from_lists(ENCODERS, &without);
    assert_eq!(caps.formats(Kind::Audio), []);
}

#[test]
fn muxer_names_are_read_without_the_legend() {
    let list = "\
File formats:
 D. = Demuxing supported
 .E = Muxing supported
 --
  E 3g2             3GP2 (3GPP2 file format)
  E  d sdl,sdl2     SDL2 output device
 D   wav             WAV / WAVE (Waveform Audio)
";
    let names = parse_muxer_list(list);
    let mut names: Vec<&str> = names.iter().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["3g2", "sdl", "sdl2"]);
}

#[test]
fn an_ffmpeg_that_does_not_run_offers_nothing() {
    let caps = Capabilities::probe(Path::new("no-such-ffmpeg"));
    for kind in KINDS {
        assert_eq!(caps.formats(kind), []);
    }
}

#[test]
fn release_builds_show_conversion_only_when_asked() {
    assert!(shown(true, None));
    assert!(shown(false, Some(OsStr::new("1"))));
    assert!(!shown(false, None));
    assert!(!shown(false, Some(OsStr::new("0"))));
}

/// The ids are saved in the settings: one that changes loses the choice of the user.
#[test]
fn the_saved_ids_stay_as_they_are() {
    let ids: Vec<&str> = [Kind::Picture, Kind::Video]
        .into_iter()
        .flat_map(Format::all_for)
        .map(|format| format.id())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(
        ids,
        [
            "aiff", "alac", "avif", "bmp", "flac", "gif", "jpg", "m4a", "mkv", "mov", "mp3", "mp4",
            "ogg", "opus", "png", "qoi", "tga", "tiff", "wav", "webm", "webp",
        ]
    );
}

/// Every format of sound, each with the encoder and the muxer it needs.
#[test]
fn every_sound_format_is_offered_by_a_build_that_has_it_all() {
    let encoders = "libmp3lame aac libopus libvorbis flac alac pcm_s16le pcm_s24le \
                    pcm_s16be pcm_s24be";
    let encoders: String = encoders
        .split_whitespace()
        .map(|name| format!(" A....D {name} name\n"))
        .collect();
    let muxers: String = "mp3 ipod opus ogg flac wav aiff"
        .split_whitespace()
        .map(|name| format!("  E  {name} name\n"))
        .collect();
    let caps = Capabilities::from_lists(&encoders, &muxers);
    assert_eq!(caps.formats(Kind::Audio), Format::all_for(Kind::Audio));
}

#[test]
fn the_inputs_are_videos_songs_and_pictures() {
    let kinds: Vec<_> = input_formats().iter().map(|formats| formats.kind).collect();
    assert_eq!(
        kinds,
        [MediaKind::Video, MediaKind::Audio, MediaKind::Image]
    );
}

#[test]
fn the_name_of_a_file_says_its_kind() {
    let kind = |name: &str| kind_of(Path::new(name));
    assert_eq!(kind("a.MP3"), Some(Kind::Audio));
    assert_eq!(kind("a.jpg"), Some(Kind::Picture));
    assert_eq!(kind("a.mkv"), Some(Kind::Video));
    // A 3D model is never converted.
    assert_eq!(kind("a.glb"), None);
    assert_eq!(kind("a"), None);
}

#[test]
fn the_codecs_that_can_be_read_are_listed_by_both_names() {
    let text = "Decoders:\n V..... = Video\n ------\n\
                \x20A....D aac                  AAC (Advanced Audio Coding)\n\
                \x20A....D dca                  DCA (DTS Coherent Acoustics) (codec dts)\r\n\
                \x20A....D apac                 Marian's A-pac audio\n";
    let mut caps = Capabilities::from_lists("", "");
    // Not known: nothing is left out for it.
    assert!(caps.decodes("ac4"));
    caps.decoders = parse_decoder_list(text);
    for (codec, reads) in [
        ("aac", true),
        ("dts", true),
        ("dca", true),
        ("apac", true),
        ("apple_apac", false),
        ("ac4", false),
        ("", false),
    ] {
        assert_eq!(caps.decodes(codec), reads, "{codec}");
    }
}
