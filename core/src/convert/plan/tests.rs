use std::ffi::OsString;

use super::*;
use crate::cast::media::{
    AudioCodec, AudioStream, CastMedia, Container, Hdr, VideoCodec, VideoStream,
};
use crate::convert::read::{AudioFacts, Cover};
use crate::convert::{Format, Quality};

/// What a WAV takes beyond its samples, at most.
const ROOM: u64 = 64 * 1024;

fn caps() -> Capabilities {
    Capabilities::from_lists(
        " A....D pcm_s16le   PCM signed 16-bit little-endian\n",
        "  E  wav             WAV / WAVE (Waveform Audio)\n",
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
        sample_rate: rate,
        depth: 16,
        language: None,
        title: None,
    });
}

/// Ten seconds of stereo FLAC at 44.1 kHz.
fn song() -> MediaFacts {
    let mut facts = MediaFacts {
        media: CastMedia {
            container: Container::Flac,
            duration: Some(10.0),
            video: None,
            audio: Vec::new(),
            subtitles: Vec::new(),
        },
        audio: Vec::new(),
        cover: None,
        chapters: 0,
        bytes: 160_000,
    };
    add_track(&mut facts, 0, 2, 44_100, false);
    facts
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
    };
    plan_media(facts, choice, &caps())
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

#[test]
fn a_cover_is_reported_lost() {
    let mut facts = song();
    facts.cover = Some(Cover {
        ff_index: 1,
        codec: "mjpeg".into(),
    });
    assert_eq!(work(&facts).lost, [Loss::Cover]);
}

#[test]
fn chapters_are_reported_lost() {
    let mut facts = song();
    facts.chapters = 2;
    assert_eq!(work(&facts).lost, [Loss::Chapters]);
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
    for format in [Format::Mp3, Format::Jpg, Format::Mp4] {
        assert_eq!(
            plan_to(&song(), format),
            Plan::Refuse(Refusal::NotOffered(format))
        );
    }
    let choice = Choice {
        format: Format::Wav,
        quality: Quality::High,
    };
    assert_eq!(
        plan_media(&song(), choice, &Capabilities::default()),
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

#[test]
fn a_step_by_hand_is_what_the_batch_runs() {
    let step = |format| {
        let choice = Choice {
            format,
            quality: Quality::High,
        };
        crate::convert::ffmpeg_step(&song(), choice, &caps())
    };
    let planned = work(&song());
    let Task::Ffmpeg(args) = planned.task;
    assert_eq!(step(Format::Wav), Some((planned.lane, args)));
    // What a batch does not convert has no step.
    assert_eq!(step(Format::Mp3), None);
}
