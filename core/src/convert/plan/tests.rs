use std::ffi::OsString;

use super::*;
use crate::cast::media::{
    AudioCodec, AudioStream, CastMedia, Container, Hdr, VideoCodec, VideoStream,
};
use crate::convert::read::{AudioFacts, Chapter, Cover};
use crate::convert::{Format, Kind, Quality};
use crate::media::encoders::EncoderCaps;

/// What a WAV takes beyond its samples, at most.
const ROOM: u64 = 64 * 1024;

fn caps() -> Capabilities {
    Capabilities::from_lists(
        " A....D pcm_s16le   PCM signed 16-bit little-endian\n \
         A....D pcm_s24le   PCM signed 24-bit little-endian\n \
         A....D pcm_s16be   PCM signed 16-bit big-endian\n \
         A....D pcm_s24be   PCM signed 24-bit big-endian\n \
         A....D libmp3lame  libmp3lame MP3\n \
         A....D aac         AAC\n \
         A....D flac        FLAC\n \
         A....D alac        ALAC\n \
         A....D libopus     libopus Opus\n \
         A....D libvorbis   libvorbis\n",
        "  E  wav             WAV / WAVE\n \
          E  aiff            Audio IFF\n \
          E  mp3             MP3\n \
          E  ipod            iPod\n \
          E  flac            raw FLAC\n \
          E  opus            Ogg Opus\n \
          E  ogg             Ogg\n",
    )
}

/// Adds a track of `channels` at `rate`, as the stream `ff_index` of the file.
fn add_track(facts: &mut MediaFacts, ff_index: i64, channels: u8, rate: u32, default: bool) {
    facts.media.audio.push(AudioStream {
        id: facts.media.audio.len() as i64 + 1,
        ff_index: Some(ff_index),
        codec: AudioCodec::Flac,
        channels,
        default,
    });
    facts.audio.push(AudioFacts {
        ff_index,
        codec_name: "flac".into(),
        sample_rate: rate,
        layout: None,
        depth: 16,
        language: None,
        title: None,
        bitrate: None,
        delay: std::time::Duration::ZERO,
        over_24_bits: false,
    });
}

/// Ten seconds of stereo FLAC at 44.1 kHz.
fn song() -> MediaFacts {
    let mut facts = MediaFacts {
        videos: Vec::new(),
        subtitles: Vec::new(),
        media: CastMedia {
            container: Container::Flac,
            duration: Some(10.0),
            video: None,
            audio: Vec::new(),
            subtitles: Vec::new(),
        },
        audio: Vec::new(),
        cover: None,
        tags: Vec::new(),
        tags_cut: false,
        chapters: Vec::new(),
        bytes: 160_000,
        video_facts: Default::default(),
    };
    add_track(&mut facts, 0, 2, 44_100, false);
    facts
}

fn chapters(starts: &[f64]) -> Vec<Chapter> {
    let chapter = |&start| Chapter { start, title: None };
    starts.iter().map(chapter).collect()
}

fn picture() -> VideoStream {
    VideoStream {
        ff_index: Some(0),
        codec: VideoCodec::H264,
        profile: None,
        bit_depth: 8,
        width: 1920,
        height: 1080,
        fps: Some(25.0),
        hdr: Hdr::Sdr,
    }
}

fn plan_to(facts: &MediaFacts, format: Format) -> Plan {
    let choice = Choice {
        format,
        quality: Quality::High,
        size: Default::default(),
    };
    plan_media(facts, choice, &caps(), &EncoderCaps::default(), None)
}

fn work(facts: &MediaFacts) -> Work {
    match plan_to(facts, Format::Wav) {
        Plan::Work(work) => work,
        other => panic!("{other:?}"),
    }
}

fn wav_args(stream: &str) -> Task {
    let args = [
        "-map",
        stream,
        "-map_metadata",
        "0",
        "-vn",
        "-sn",
        "-dn",
        "-c:a",
        "pcm_s16le",
        "-threads",
        "1",
        "-rf64",
        "auto",
        "-f",
        "wav",
    ];
    Task::Ffmpeg(args.map(OsString::from).to_vec())
}

#[test]
fn a_song_becomes_wav() {
    assert_eq!(
        work(&song()),
        Work {
            lane: Lane::Light,
            lost: Vec::new(),
            seconds: Some(10.0),
            whole: Some(Whole {
                seconds: 10.0,
                stream: 0,
                end_tells: false,
            }),
            bytes: Some(10 * 44_100 * 2 * 2 + ROOM),
            task: wav_args("0:0"),
        }
    );
}

#[test]
fn the_default_track_is_taken_by_its_stream_number() {
    let mut facts = song();
    add_track(&mut facts, 3, 6, 48_000, true);
    let work = work(&facts);
    assert_eq!(work.task, wav_args("0:3"));
    assert_eq!(work.bytes, Some(10 * 48_000 * 6 * 2 + ROOM));
}

#[test]
fn the_first_track_is_taken_when_none_is_marked() {
    let mut facts = song();
    facts.media.audio.clear();
    facts.audio.clear();
    add_track(&mut facts, 2, 2, 44_100, false);
    add_track(&mut facts, 1, 2, 44_100, false);
    assert_eq!(work(&facts).task, wav_args("0:2"));
}

#[test]
fn a_wav_is_skipped() {
    let mut facts = song();
    facts.media.container = Container::Wav;
    for (codec, depth) in [
        (AudioCodec::Pcm, 16),
        (AudioCodec::Pcm, 24),
        (AudioCodec::Other("adpcm_ms".into()), 16),
    ] {
        facts.media.audio[0].codec = codec;
        facts.audio[0].depth = depth;
        assert_eq!(plan_to(&facts, Format::Wav), Plan::Skip(Skip::SameFormat));
    }
}

fn cover(codec: &str) -> Option<Cover> {
    Some(Cover {
        stream: Some("0:1".into()),
        codec: codec.into(),
        bytes: None,
    })
}

fn tag(name: &str, value: &str) -> (String, String) {
    (name.into(), value.into())
}

/// The arguments of a plan, and the stream of the picture that goes in as a tag.
fn arguments(facts: &MediaFacts, format: Format) -> (Vec<String>, Option<String>, Vec<Loss>) {
    let Plan::Work(work) = plan_at(facts, format, Quality::Medium) else {
        panic!("{format:?}");
    };
    let (args, picture) = match work.task {
        Task::Ffmpeg(args) => (args, None),
        Task::FfmpegFed { args, picture, .. } => (args, picture.map(|p| p.stream)),
        Task::Video(_) | Task::Gif(_) | Task::Picture { .. } => panic!("sound only"),
    };
    let args = args.into_iter().map(|a| a.into_string().unwrap()).collect();
    (args, picture, work.lost)
}

fn holds(args: &[String], run: &[&str]) -> bool {
    args.windows(run.len()).any(|window| window == run)
}

#[test]
fn a_cover_is_copied_taken_as_a_tag_or_reported_lost() {
    let mut facts = song();
    facts.media.container = Container::Mp4;
    facts.cover = cover("mjpeg");
    for &format in Format::all_for(Kind::Audio) {
        let (args, picture, lost) = arguments(&facts, format);
        let copied = holds(&args, &["-c:v", "copy", "-disposition:v", "attached_pic"]);
        let tag = holds(&args, &["-map_metadata:s:a", "1:g"]);
        match format {
            Format::Wav => assert!(!copied && !tag && lost == [Loss::Cover]),
            Format::Opus | Format::Ogg => {
                assert!(!copied && tag && lost.is_empty(), "{format:?}: {args:?}");
                assert_eq!(picture.as_deref(), Some("0:1"));
                assert!(holds(&args[..4], &["-f", "ffmetadata", "-i", "pipe:0"]));
            }
            _ => {
                assert!(copied && !tag && lost.is_empty(), "{format:?}: {args:?}");
                assert!(holds(&args, &["-map", "0:1"]) && !holds(&args, &["-vn"]));
                assert_eq!(picture, None);
            }
        }
    }
}

#[test]
fn a_picture_a_format_refuses_is_reported_lost() {
    let mut facts = song();
    facts.cover = cover("webp");
    for format in [Format::M4a, Format::Alac, Format::Wav] {
        assert_eq!(arguments(&facts, format).2, [Loss::Cover], "{format:?}");
    }
    assert!(arguments(&facts, Format::Mp3).2.is_empty());
    facts.cover = cover("jpeg2000");
    assert_eq!(arguments(&facts, Format::Opus).2, [Loss::Cover]);
}

#[test]
fn a_picture_ffmpeg_does_not_see_is_reported_lost() {
    let mut facts = song();
    facts.cover = cover("png");
    facts.cover.as_mut().unwrap().stream = None;
    for &format in Format::all_for(Kind::Audio) {
        if format != Format::Flac {
            assert_eq!(arguments(&facts, format).2, [Loss::Cover], "{format:?}");
        }
    }
}

/// The tags set through the metadata file.
fn fed(facts: &MediaFacts, format: Format) -> Vec<(String, String)> {
    let Plan::Work(work) = plan_at(facts, format, Quality::Medium) else {
        panic!("{format:?}");
    };
    match work.task {
        Task::Ffmpeg(_) => Vec::new(),
        Task::FfmpegFed { tags, .. } => tags,
        Task::Video(_) | Task::Gif(_) | Task::Picture { .. } => panic!("sound only"),
    }
}

#[test]
fn a_wav_has_no_place_for_some_tags() {
    let mut facts = song();
    facts.media.container = Container::Mp4;
    facts.tags = vec![tag("title", "a"), tag("track", "1"), tag("comment", "c")];
    assert!(arguments(&facts, Format::Wav).2.is_empty());
    for name in ["album_artist", "disc", "composer", "lyrics"] {
        let mut facts = facts.clone();
        facts.tags.push(tag(name, "x"));
        assert_eq!(arguments(&facts, Format::Wav).2, [Loss::Tags], "{name}");
        for format in [
            Format::Mp3,
            Format::M4a,
            Format::Flac,
            Format::Opus,
            Format::Aiff,
        ] {
            assert!(arguments(&facts, format).2.is_empty(), "{name} {format:?}");
        }
    }
}

#[test]
fn ogg_keeps_its_tags_on_the_stream() {
    let mut facts = song();
    facts.media.container = Container::Ogg;
    let (args, ..) = arguments(&facts, Format::Mp3);
    assert!(holds(&args, &["-map_metadata", "0:s:a:0"]), "{args:?}");
    facts.media.container = Container::Flac;
    let (args, ..) = arguments(&facts, Format::Mp3);
    assert!(holds(&args, &["-map_metadata", "0"]), "{args:?}");
}

#[test]
fn a_comment_kept_by_language_gets_its_plain_name() {
    let mut facts = song();
    facts.media.container = Container::Mp3;
    facts.tags = vec![tag("comment-eng", "a=b"), tag("lyrics-XXX", "la")];
    let plain = [tag("comment", "a=b"), tag("lyrics", "la")];
    for format in [Format::M4a, Format::Flac, Format::Opus] {
        let (args, _, lost) = arguments(&facts, format);
        assert!(lost.is_empty(), "{format:?}: {lost:?}");
        assert_eq!(fed(&facts, format), plain, "{format:?}");
        assert!(holds(&args, &["-map_metadata", "1", "-map_metadata", "0"]));
        for name in ["comment-eng=", "lyrics-XXX="] {
            assert!(holds(&args, &["-metadata", name]), "{format:?}: {name}");
        }
    }
    // A WAV has a place for the comment only.
    assert_eq!(arguments(&facts, Format::Wav).2, [Loss::Tags]);
    // ID3 writes them as it read them.
    let (args, ..) = arguments(&facts, Format::Aiff);
    assert!(fed(&facts, Format::Aiff).is_empty() && !holds(&args, &["-metadata"]));
}

#[test]
fn no_text_of_a_tag_is_on_the_command_line() {
    let mut facts = song();
    facts.media.container = Container::Mp3;
    let name = format!("comment-{}-eng", "d".repeat(40_000));
    facts.tags = vec![
        tag(&name, &"\"".repeat(40_000)),
        tag("lyrics-eng", &"b".repeat(40_000)),
        tag("title", &"\u{e0}".repeat(40_000)),
    ];
    for format in [Format::M4a, Format::Flac, Format::Opus, Format::Wav] {
        let (args, ..) = arguments(&facts, format);
        let length: usize = args.iter().map(String::len).sum();
        assert!(length < 1_000, "{format:?}: {length}");
    }
}

#[test]
fn only_a_text_that_is_said_elsewhere_is_no_loss() {
    let mut facts = song();
    facts.media.container = Container::Mp3;
    facts.tags = vec![tag("comment-eng", "hello"), tag("comment-ita", "ciao")];
    assert_eq!(arguments(&facts, Format::M4a).2, [Loss::Tags]);
    assert_eq!(fed(&facts, Format::M4a), [tag("comment", "hello")]);
    assert!(arguments(&facts, Format::Flac).2.is_empty());
    facts.tags = vec![tag("date", "2001"), tag("YEAR", "2001")];
    assert!(arguments(&facts, Format::M4a).2.is_empty());
}

#[test]
fn other_names_of_the_usual_tags_get_the_usual_one() {
    let mut facts = song();
    facts.media.container = Container::Mp4;
    facts.tags = vec![
        tag("UNSYNCEDLYRICS", "la"),
        tag("YEAR", "2001"),
        tag("comment-My note-eng", "note"),
    ];
    let usual = [
        tag("comment", "note"),
        tag("lyrics", "la"),
        tag("date", "2001"),
    ];
    assert_eq!(fed(&facts, Format::M4a), usual);
    assert!(arguments(&facts, Format::M4a).2.is_empty());
    assert_eq!(fed(&facts, Format::Flac), [tag("comment", "note")]);
    assert_eq!(fed(&facts, Format::Mp3), usual[1..]);
    assert_eq!(arguments(&facts, Format::Wav).2, [Loss::Tags]);
}

#[test]
fn what_is_not_ascii_is_set_from_what_was_read() {
    let mut facts = song();
    facts.tags = vec![tag("TITLE", "Citt\u{e0}"), tag("artist", "Plain")];
    assert_eq!(fed(&facts, Format::Mp3), [tag("TITLE", "Citt\u{e0}")]);
    assert!(arguments(&facts, Format::Mp3).2.is_empty());
    // A byte that could not be read is told of.
    facts.tags = vec![tag("genre", "R\u{fffd}ck")];
    assert_eq!(arguments(&facts, Format::Mp3).2, [Loss::Tags]);
}

#[test]
fn chapters_are_reported_lost() {
    let mut facts = song();
    facts.chapters = chapters(&[0.0, 5.0]);
    assert_eq!(work(&facts).lost, [Loss::Chapters]);
}

#[test]
fn opus_and_ogg_get_their_chapters_as_comments() {
    let mut facts = song();
    facts.chapters = chapters(&[0.5, 3661.7]);
    facts.chapters[1].title = Some("Two".into());
    let comments = [
        tag("CHAPTER001", "00:00:00.500"),
        tag("CHAPTER002", "01:01:01.700"),
        tag("CHAPTER002NAME", "Two"),
    ];
    for format in [Format::Opus, Format::Ogg] {
        let (args, _, lost) = arguments(&facts, format);
        assert!(lost.is_empty(), "{format:?}: {lost:?}");
        assert!(holds(&args, &["-map_chapters", "-1"]), "{format:?}");
        assert_eq!(fed(&facts, format), comments, "{format:?}");
    }
    // Only 999 can be numbered.
    facts.chapters = chapters(&[0.0; 1000]);
    assert_eq!(arguments(&facts, Format::Opus).2, [Loss::Chapters]);
}

#[test]
fn the_language_of_the_track_is_said_where_a_format_holds_one() {
    let mut facts = song();
    facts.audio[0].language = Some("ita".into());
    for &format in Format::all_for(Kind::Audio) {
        // FLAC into FLAC at High is skipped.
        facts.media.container = Container::Mp4;
        let (args, ..) = arguments(&facts, format);
        let stream = holds(&args, &["-metadata:s:a:0", "language=ita"]);
        let file = holds(&args, &["-metadata", "language=ita"]);
        match format {
            Format::Opus | Format::Ogg => assert!(stream && !file, "{format:?}"),
            Format::Flac | Format::Mp3 | Format::Aiff => assert!(file && !stream, "{format:?}"),
            // M4A and ALAC keep that of the track themselves; WAV holds none.
            _ => assert!(!file && !stream, "{format:?}"),
        }
    }
    for nothing in ["und", "x y", ""] {
        facts.audio[0].language = Some(nothing.into());
        let (args, ..) = arguments(&facts, Format::Opus);
        assert!(
            !args.iter().any(|a| a.starts_with("language=")),
            "{nothing:?}"
        );
    }
}

#[test]
fn a_video_gives_its_sound_and_the_picture_is_no_loss() {
    let mut facts = song();
    facts.media.container = Container::Mp4;
    facts.media.video = Some(picture());
    facts.media.audio.clear();
    facts.audio.clear();
    add_track(&mut facts, 1, 2, 48_000, true);
    let work = work(&facts);
    assert_eq!(work.lost, []);
    assert_eq!(work.task, wav_args("0:1"));
}

#[test]
fn a_file_without_sound_is_refused() {
    let mut facts = song();
    facts.media.video = Some(picture());
    facts.media.audio.clear();
    facts.audio.clear();
    assert_eq!(plan_to(&facts, Format::Wav), Plan::Refuse(Refusal::NoSound));
}

#[test]
fn a_format_that_cannot_be_written_is_refused() {
    for format in [Format::Jpg, Format::Mp4, Format::Gif] {
        assert_eq!(
            plan_to(&song(), format),
            Plan::Refuse(Refusal::NotOffered(format))
        );
    }
    let choice = Choice {
        format: Format::Wav,
        quality: Quality::High,
        size: Default::default(),
    };
    assert_eq!(
        plan_media(
            &song(),
            choice,
            &Capabilities::default(),
            &EncoderCaps::default(),
            None
        ),
        Plan::Refuse(Refusal::NotOffered(Format::Wav))
    );
}

#[test]
fn the_estimate_counts_a_part_of_a_sample_frame_as_whole() {
    let mut facts = song();
    facts.media.duration = Some(10.000_001);
    assert_eq!(work(&facts).bytes, Some(1_764_001 + ROOM));
}

#[test]
fn there_is_no_estimate_without_a_duration() {
    let mut facts = song();
    facts.media.duration = None;
    let work = work(&facts);
    assert_eq!((work.seconds, work.bytes), (None, None));
}

#[test]
fn there_is_no_estimate_without_a_sample_rate() {
    let mut facts = song();
    facts.audio[0].sample_rate = 0;
    assert_eq!(work(&facts).bytes, None);
}

#[test]
fn there_is_no_estimate_where_the_duration_may_be_a_guess() {
    for container in [Container::Mp3, Container::Aac] {
        let mut facts = song();
        facts.media.container = container;
        let work = work(&facts);
        assert_eq!((work.seconds, work.bytes), (Some(10.0), None));
    }
}

#[test]
fn a_w64_is_not_taken_for_a_wav() {
    let mut facts = song();
    facts.media.container = Container::Other("w64".into());
    assert_eq!(work(&facts).task, wav_args("0:0"));
}

#[test]
fn an_absurd_estimate_does_not_overflow() {
    let mut facts = song();
    facts.media.duration = Some(f64::MAX);
    facts.media.audio[0].channels = u8::MAX;
    facts.audio[0].sample_rate = u32::MAX;
    assert_eq!(work(&facts).bytes, Some(u64::MAX));
}

/// A song of `codec` in `container`, with nothing else.
fn song_of(container: Container, codec: AudioCodec, codec_name: &str) -> MediaFacts {
    let mut facts = song();
    facts.media.container = container;
    facts.media.audio[0].codec = codec;
    facts.audio[0].codec_name = codec_name.into();
    facts
}

fn plan_at(facts: &MediaFacts, format: Format, quality: Quality) -> Plan {
    plan_media(
        facts,
        Choice {
            format,
            quality,
            size: Default::default(),
        },
        &caps(),
        &EncoderCaps::default(),
        None,
    )
}

#[test]
fn a_file_in_the_chosen_format_is_skipped_unless_a_smaller_one_is_asked() {
    use Format::*;
    let other = |name: &str| AudioCodec::Other(name.into());
    let skip = Plan::Skip(Skip::SameFormat);
    for (format, container, codec, name) in [
        (Mp3, Container::Mp3, AudioCodec::Mp3, "mp3"),
        (M4a, Container::Mp4, AudioCodec::Aac, "aac"),
        (Opus, Container::Ogg, AudioCodec::Opus, "opus"),
        (Ogg, Container::Ogg, AudioCodec::Vorbis, "vorbis"),
        (Flac, Container::Flac, AudioCodec::Flac, "flac"),
        (Alac, Container::Mp4, other("alac"), "alac"),
        (
            Aiff,
            Container::Other("aiff".into()),
            AudioCodec::Pcm,
            "pcm_s16be",
        ),
    ] {
        let facts = song_of(container, codec, name);
        assert_eq!(plan_at(&facts, format, Quality::High), skip, "{format:?}");
        for quality in [Quality::Medium, Quality::Small] {
            let again = plan_at(&facts, format, quality);
            assert_eq!(again == skip, format.lossless(), "{format:?} {quality:?}");
        }
    }
}

#[test]
fn the_codec_and_the_container_both_count() {
    use Format::*;
    let other = |name: &str| AudioCodec::Other(name.into());
    for (format, container, codec, name) in [
        (M4a, Container::Matroska, AudioCodec::Aac, "aac"),
        (M4a, Container::Aac, AudioCodec::Aac, "aac"),
        (M4a, Container::Mp4, other("alac"), "alac"),
        (Alac, Container::Mp4, AudioCodec::Aac, "aac"),
        (Ogg, Container::Ogg, AudioCodec::Opus, "opus"),
        (Flac, Container::Ogg, AudioCodec::Flac, "flac"),
        (Wav, Container::Wav, AudioCodec::Mp3, "mp3"),
    ] {
        let facts = song_of(container.clone(), codec, name);
        let planned = plan_at(&facts, format, Quality::High);
        assert!(
            matches!(planned, Plan::Work(_)),
            "{format:?} {container:?}: {planned:?}"
        );
    }
    // A video is never in the format of a sound.
    let mut facts = song_of(Container::Mp4, AudioCodec::Aac, "aac");
    facts.media.video = Some(picture());
    assert!(matches!(plan_at(&facts, M4a, Quality::High), Plan::Work(_)));
}

#[test]
fn the_track_heard_is_taken_when_the_file_has_it() {
    let mut facts = song_of(Container::Matroska, AudioCodec::Aac, "aac");
    add_track(&mut facts, 2, 2, 44_100, true);
    add_track(&mut facts, 3, 2, 44_100, false);
    let mapped = |heard| {
        let choice = Choice {
            format: Format::Wav,
            quality: Quality::High,
            size: Default::default(),
        };
        let Plan::Work(Work {
            task: Task::Ffmpeg(args),
            ..
        }) = plan_media(&facts, choice, &caps(), &EncoderCaps::default(), heard)
        else {
            panic!("{heard:?}");
        };
        args[1].to_str().unwrap().to_owned()
    };
    assert_eq!(mapped(Some(3)), "0:3");
    assert_eq!(mapped(Some(0)), "0:0");
    assert_eq!(mapped(None), "0:2");
    assert_eq!(mapped(Some(9)), "0:2");
}

/// Nobody hears a track that has no decoder, so another one is what was meant.
#[test]
fn a_track_nothing_reads_gives_way_to_one_that_can_be_read() {
    let mut facts = song_of(Container::Mp4, AudioCodec::Aac, "aac");
    add_track(&mut facts, 2, 2, 44_100, true);
    add_track(&mut facts, 3, 2, 44_100, false);
    let mut caps = caps();
    caps.decoders = ["aac".to_string()].into();
    let mapped = |facts: &MediaFacts, heard| {
        let choice = Choice {
            format: Format::Mp3,
            quality: Quality::High,
            size: Default::default(),
        };
        match plan_media(facts, choice, &caps, &EncoderCaps::default(), heard) {
            Plan::Work(Work {
                task: Task::Ffmpeg(args),
                ..
            }) => args[1].to_str().unwrap().to_owned(),
            other => format!("{other:?}"),
        }
    };
    for track in &mut facts.audio {
        track.codec_name = "aac".into();
    }
    // The default one, then the one that is heard, then all.
    facts.audio[1].codec_name = "ac4".into();
    assert_eq!(mapped(&facts, None), "0:0");
    assert_eq!(mapped(&facts, Some(2)), "0:0");
    assert_eq!(mapped(&facts, Some(3)), "0:3");
    facts.audio[0].codec_name = "ac4".into();
    assert_eq!(mapped(&facts, Some(0)), "0:3");
    facts.audio[2].codec_name = "ac4".into();
    let refused = "Refuse(Unreadable(\"no decoder for \\\"ac4\\\"\"))";
    assert_eq!(mapped(&facts, None), refused);
}

#[test]
fn chapters_are_kept_where_the_format_has_them() {
    use Format::*;
    let mut facts = song_of(Container::Matroska, AudioCodec::Wma, "wmav2");
    facts.chapters = chapters(&[0.0, 5.0]);
    for &format in Format::all_for(Kind::Audio) {
        let Plan::Work(work) = plan_at(&facts, format, Quality::High) else {
            panic!("{format:?}");
        };
        let kept = matches!(format, Mp3 | M4a | Alac | Opus | Ogg | Aiff);
        assert_eq!(work.lost.is_empty(), kept, "{format:?}: {:?}", work.lost);
        assert_eq!(work.lane, Lane::Light);
    }
}

#[test]
fn a_copy_is_no_bigger_than_its_source() {
    let mut facts = song_of(Container::Matroska, AudioCodec::Aac, "aac");
    facts.bytes = 1000;
    let Plan::Work(work) = plan_at(&facts, Format::M4a, Quality::High) else {
        panic!();
    };
    assert_eq!(work.bytes, Some(1000 + ROOM));
}

#[test]
fn a_step_by_hand_is_what_the_batch_runs() {
    let step = |facts: &MediaFacts, format| {
        let choice = Choice {
            format,
            quality: Quality::High,
            size: Default::default(),
        };
        let nothing = std::path::Path::new("nothing");
        crate::convert::ffmpeg_step(facts, choice, &caps(), nothing, nothing).unwrap()
    };
    let planned = work(&song());
    let Task::Ffmpeg(args) = planned.task else {
        panic!("{:?}", planned.task);
    };
    let run = step(&song(), Format::Wav).unwrap();
    assert_eq!(
        (run.lane, run.args, run.input),
        (planned.lane, Some(args), vec![])
    );
    // A title that is not ASCII is given on the standard input, so the step brings it.
    let mut facts = song();
    facts.tags = vec![("title".into(), "Città".into())];
    let run = step(&facts, Format::Wav).unwrap();
    let args = run.args.unwrap();
    assert!(args.iter().any(|arg| arg == "pipe:0"), "{args:?}");
    assert!(
        String::from_utf8(run.input)
            .unwrap()
            .contains("title=Città")
    );
    // What a batch does not convert has no step.
    let mut facts = song();
    facts.audio.clear();
    facts.media.audio.clear();
    assert!(step(&facts, Format::Mp3).is_none());
}

#[test]
fn an_aiff_that_would_pass_4_gib_is_refused_before_it_is_written() {
    let mut facts = song();
    facts.audio[0].sample_rate = 192_000;
    facts.audio[0].depth = 24;
    // 4.6 GB of samples.
    facts.media.duration = Some(4000.0);
    for container in [
        Container::Wav,
        Container::Mp4,
        Container::Matroska,
        Container::Other("aiff".into()),
        Container::Other("w64".into()),
    ] {
        facts.media.container = container.clone();
        assert_eq!(
            plan_to(&facts, Format::Aiff),
            Plan::Refuse(Refusal::TooLong),
            "{container:?}"
        );
    }
    // The same for the sound of a video, from the track that can be read.
    let mut film = facts.clone();
    film.media.container = Container::Mp4;
    film.media.video = Some(picture());
    add_track(&mut film, 1, 2, 192_000, true);
    film.audio[1].codec_name = "ac4".into();
    film.video_facts.in_parts = vec![0, 1];
    let mut reads = caps();
    reads.decoders = [film.audio[0].codec_name.clone()].into();
    let choice = Choice {
        format: Format::Aiff,
        quality: Quality::High,
        size: Default::default(),
    };
    let planned = plan_media(&film, choice, &reads, &EncoderCaps::default(), Some(1));
    assert_eq!(planned, Plan::Refuse(Refusal::TooLong));
    // What another container says of its length may be far from it: the file is measured once
    // written.
    for container in [
        Container::Flac,
        Container::Ogg,
        Container::Other("mpegts".into()),
    ] {
        facts.media.container = container.clone();
        assert!(
            matches!(plan_to(&facts, Format::Aiff), Plan::Work(_)),
            "{container:?}"
        );
    }
    facts.media.container = Container::Wav;
    // A WAV has a header for any size, and ALAC has that of 64 bits.
    for format in [Format::Wav, Format::Alac] {
        assert!(
            matches!(plan_to(&facts, format), Plan::Work(_)),
            "{format:?}"
        );
    }
    // 3.5 GB.
    facts.media.duration = Some(3000.0);
    assert!(matches!(plan_to(&facts, Format::Aiff), Plan::Work(_)));
}

#[test]
fn a_length_is_held_against_the_output_only_where_it_can_be_trusted() {
    let whole = |facts: &MediaFacts| match plan_to(facts, Format::Mp3) {
        Plan::Work(work) => work.whole,
        other => panic!("{other:?}"),
    };
    let told = |facts: &MediaFacts| {
        let whole = whole(facts).unwrap();
        assert_eq!((whole.seconds, whole.stream), (10.0, 0));
        whole.end_tells
    };
    let mut facts = song();
    // Its header may count more than it holds.
    assert!(!told(&facts));
    for container in [
        Container::Mp4,
        Container::Wav,
        Container::Other("aiff".into()),
    ] {
        facts.media.container = container.clone();
        assert!(told(&facts), "{container:?}");
    }
    facts.media.container = Container::Mp4;
    facts.chapters = chapters(&[0.0]);
    assert!(!told(&facts));
    facts.chapters.clear();
    for container in [
        Container::Mp3,
        Container::Aac,
        // Its length may count the time before its first sample.
        Container::Ogg,
        Container::Matroska,
        Container::WebM,
        Container::Other("mpegts".into()),
    ] {
        facts.media.container = container.clone();
        // An MP3 into MP3 would be skipped.
        facts.media.audio[0].codec = AudioCodec::Flac;
        assert_eq!(whole(&facts), None, "{container:?}");
    }
    // The sound may end before the picture, or before another track.
    facts.media.container = Container::Mp4;
    facts.media.video = Some(picture());
    assert_eq!(whole(&facts), None);
    facts.media.video = None;
    add_track(&mut facts, 1, 2, 44_100, false);
    assert_eq!(whole(&facts), None);
}

#[test]
fn a_cover_known_to_be_too_large_is_told_before_the_start() {
    let mut facts = song();
    facts.media.container = Container::Mp3;
    facts.media.audio[0].codec = AudioCodec::Mp3;
    let mut picture = cover("mjpeg").unwrap();
    let told = |facts: &MediaFacts, format| arguments(facts, format).2;
    for (bytes, lost_by_flac, lost_by_ogg) in [
        (None, false, false),
        (Some(1 << 20), false, false),
        (Some(17 << 20), true, false),
        (Some(33 << 20), true, true),
    ] {
        picture.bytes = bytes;
        facts.cover = Some(picture.clone());
        for (format, lost) in [
            (Format::Flac, lost_by_flac),
            (Format::Ogg, lost_by_ogg),
            (Format::M4a, false),
            (Format::Aiff, false),
        ] {
            let expected: &[Loss] = if lost { &[Loss::Cover] } else { &[] };
            assert_eq!(told(&facts, format), expected, "{bytes:?} {format:?}");
        }
    }
}

#[test]
fn the_album_artist_with_a_space_gets_its_usual_name() {
    let mut facts = song();
    facts.tags = vec![tag("ALBUM ARTIST", "Various")];
    for format in [Format::M4a, Format::Alac, Format::Mp3] {
        let Plan::Work(work) = plan_at(&facts, format, Quality::Medium) else {
            panic!("{format:?}");
        };
        let Task::FfmpegFed { args, tags, .. } = work.task else {
            panic!("{format:?}");
        };
        assert_eq!(tags, [tag("album_artist", "Various")], "{format:?}");
        assert!(args.contains(&"ALBUM ARTIST=".into()), "{format:?}");
        assert_eq!(work.lost, [], "{format:?}");
    }
    // A WAV has no place for it under any name.
    assert_eq!(arguments(&facts, Format::Wav).2, [Loss::Tags]);
}

#[test]
fn more_chapters_than_a_table_of_id3_counts_are_told_lost() {
    let mut facts = song();
    for (count, lost) in [(255, false), (256, true)] {
        facts.chapters = chapters(&(0..count).map(f64::from).collect::<Vec<_>>());
        for format in [Format::Mp3, Format::Aiff] {
            let expected: &[Loss] = if lost { &[Loss::Chapters] } else { &[] };
            assert_eq!(arguments(&facts, format).2, expected, "{count} {format:?}");
        }
        assert_eq!(arguments(&facts, Format::M4a).2, []);
    }
}
