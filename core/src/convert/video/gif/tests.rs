use std::time::Duration;

use super::*;
use crate::cast::media::Hdr;
use crate::convert::plan::{Lane, Loss, Task, Work, plan_media};
use crate::convert::read::{Colour, DolbyVision};
use crate::convert::video::tests::{AMF, NONE, caps, film};
use crate::convert::{Choice, Quality};

fn planned(facts: &MediaFacts) -> Plan {
    let choice = Choice {
        format: Format::Gif,
        quality: Quality::High,
    };
    plan_media(facts, choice, &caps(), &NONE, None)
}

#[track_caller]
fn work(facts: &MediaFacts) -> (Work, Gif) {
    match planned(facts) {
        Plan::Work(work) => {
            let Task::Gif(gif) = work.task.clone() else {
                panic!("{:?}", work.task);
            };
            (work, gif)
        }
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn refusal(facts: &MediaFacts) -> Refusal {
    match planned(facts) {
        Plan::Refuse(refusal) => refusal,
        other => panic!("{other:?}"),
    }
}

/// What `ffmpeg` is given after the input, as one line.
fn said(gif: &Gif) -> String {
    let args = gif.args();
    let words: Vec<_> = args.output.iter().map(|a| a.to_string_lossy()).collect();
    words.join(" ")
}

fn input(gif: &Gif) -> String {
    let args = gif.args();
    let words: Vec<_> = args.input.iter().map(|a| a.to_string_lossy()).collect();
    words.join(" ")
}

fn lasting(seconds: Option<f64>) -> MediaFacts {
    let mut facts = film();
    facts.media.duration = seconds;
    facts
}

#[test]
fn the_command_reads_the_file_once_and_loops_for_ever() {
    let (work, gif) = work(&film());
    assert_eq!(work.lane, Lane::Processor);
    assert_eq!(work.lost, []);
    assert_eq!(work.seconds, Some(10.0));
    assert_eq!(input(&gif), "-t 65");
    assert_eq!(
        said(&gif),
        "-map 0:0 -filter:v:0 fps=12,\
         metadata=mode=add:key=n:value=1,metadata=mode=print:file='pipe\\:1':direct=1,\
         scale=w='min(480,round(iw*if(gt(sar,0),sar,1)))'\
         :h='max(1,round(ow*ih/(iw*if(gt(sar,0),sar,1))))':flags=lanczos,setsar=1,\
         split[a][b];[a]palettegen=stats_mode=diff[p];\
         [b][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle -loop 0 -f gif"
    );
}

#[test]
fn a_minute_is_accepted_and_61_seconds_are_not() {
    for seconds in [59.0, 60.0, 60.09] {
        work(&lasting(Some(seconds)));
    }
    for seconds in [Some(60.2), Some(61.0), Some(7200.0), None] {
        assert_eq!(
            refusal(&lasting(seconds)),
            Refusal::TooLongForGif,
            "{seconds:?}"
        );
    }
}

#[test]
fn the_length_is_that_of_the_picture_where_it_is_known() {
    let mut facts = lasting(Some(200.0));
    facts.video_facts.picture_duration = Some(Duration::from_secs(30));
    let (work, gif) = work(&facts);
    assert_eq!(work.seconds, Some(30.0));
    assert_eq!(gif.length_ms, 30_000);
    facts.media.duration = None;
    assert!(matches!(planned(&facts), Plan::Work(_)));
    facts.video_facts.picture_duration = Some(Duration::from_secs(61));
    facts.media.duration = Some(30.0);
    assert_eq!(refusal(&facts), Refusal::TooLongForGif);
}

#[test]
fn an_upright_video_stays_upright() {
    let mut facts = film();
    facts.video_facts.rotation = 90;
    let (_, gif) = work(&facts);
    // `ffmpeg` turns it by itself.
    assert_eq!(input(&gif), "-t 65");
    assert!(!said(&gif).contains("transpose"), "{}", said(&gif));

    facts.video_facts.interlaced = true;
    let (_, gif) = work(&facts);
    assert_eq!(input(&gif), "-t 65 -display_rotation:0 0");
    assert!(
        said(&gif).contains("bwdif=mode=send_frame,fps=12,metadata=")
            && said(&gif).contains("direct=1,transpose=clock,scale="),
        "{}",
        said(&gif)
    );
}

#[test]
fn the_memory_is_that_of_the_pictures_held() {
    let memory = |width, height, rotation, seconds, fps, depth| {
        let mut facts = lasting(Some(seconds));
        let picture = facts.media.video.as_mut().unwrap();
        (picture.width, picture.height) = (width, height);
        (picture.fps, picture.bit_depth) = (fps, depth);
        facts.video_facts.rotation = rotation;
        work(&facts).1.memory
    };
    const MB: u64 = 1_000_000;
    let near = |memory: u64, expected: u64| {
        assert!(
            memory.abs_diff(expected * MB) < 30 * MB,
            "{memory} {expected}"
        );
    };
    // As measured.
    near(memory(1920, 1080, 0, 60.0, Some(30.0), 8), 575);
    near(memory(1920, 1080, 90, 60.0, Some(30.0), 8), 1385);
    near(memory(320, 184, 0, 60.0, Some(30.0), 8), 262);
    near(memory(3840, 2160, 0, 60.0, Some(30.0), 8), 885);
    near(memory(3840, 2160, 0, 60.0, Some(24.0), 10), 1300);
    // Half the time, or half the pictures, holds half of them.
    near(memory(1920, 1080, 0, 30.0, Some(30.0), 8), 387);
    near(memory(1920, 1080, 0, 60.0, Some(6.0), 8), 387);
}

#[test]
fn the_time_to_choose_the_colours_grows_with_what_is_drawn() {
    // 720 pictures of 480 by 270, and of 480 by 854, at five million pixels a second.
    let choosing = |rotation| {
        let mut facts = lasting(Some(60.0));
        facts.video_facts.rotation = rotation;
        work(&facts).1.choosing_secs
    };
    assert_eq!((choosing(0), choosing(90)), (18, 59));
}

#[test]
fn pictures_are_not_made_up_for_a_slow_source() {
    let mut facts = film();
    for (fps, kept) in [
        (Some(30.0), "fps=12,"),
        (Some(12.0), "fps=12,"),
        (
            Some(5.0),
            "select='isnan(prev_selected_t)+gt(floor(t*12),floor(prev_selected_t*12))',",
        ),
        (
            None,
            "select='isnan(prev_selected_t)+gt(floor(t*12),floor(prev_selected_t*12))',",
        ),
    ] {
        facts.media.video.as_mut().unwrap().fps = fps;
        let said = said(&work(&facts).1);
        assert!(
            said.contains(&format!("-filter:v:0 {kept}metadata=")),
            "{fps:?}: {said}"
        );
    }
}

#[test]
fn the_colours_of_the_source_are_said_and_wide_ones_brought_in() {
    let mut facts = film();
    facts.video_facts.colour = Colour {
        range: Some("tv"),
        matrix: Some("bt709"),
        primaries: Some("bt709"),
        transfer: Some("bt709"),
        ..Colour::default()
    };
    let narrow = said(&work(&facts).1);
    assert!(
        narrow.contains(
            "setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709,scale="
        ),
        "{narrow}"
    );
    assert!(!narrow.contains("out_primaries"), "{narrow}");
    for primaries in ["bt2020", "smpte432", "smpte431"] {
        facts.video_facts.colour.primaries = Some(primaries);
        let wide = said(&work(&facts).1);
        assert!(
            wide.contains(":flags=lanczos:out_primaries=bt709,setsar=1"),
            "{wide}"
        );
    }
}

#[test]
fn hdr_is_never_made_into_a_gif() {
    for range in [Hdr::Hdr10, Hdr::Hlg] {
        let mut facts = film();
        facts.media.video.as_mut().unwrap().hdr = range;
        assert_eq!(refusal(&facts), Refusal::Hdr, "{range:?}");
    }
    let mut facts = film();
    facts.media.video.as_mut().unwrap().hdr = Hdr::Hdr10;
    let dolby = |has_base, sdr_base| DolbyVision {
        profile: 8,
        has_base,
        sdr_base,
    };
    facts.video_facts.dolby_vision = Some(dolby(true, false));
    assert_eq!(refusal(&facts), Refusal::Hdr);
    facts.video_facts.dolby_vision = Some(dolby(false, false));
    assert_eq!(refusal(&facts), Refusal::DolbyVisionOnly);
    // The base is of normal colours, whatever the file is tagged.
    facts.video_facts.dolby_vision = Some(dolby(true, true));
    let (work, gif) = work(&facts);
    assert_eq!(work.lost, []);
    assert!(said(&gif).contains("color_trc=bt709"), "{}", said(&gif));
}

#[test]
fn a_matrix_the_scaler_cannot_carry_is_refused() {
    let mut facts = film();
    facts.video_facts.colour.unscaled = true;
    assert_eq!(refusal(&facts), Refusal::Colours);
}

#[test]
fn a_moving_picture_is_all_that_is_kept() {
    let mut facts = film();
    facts.video_facts.spherical = true;
    facts.video_facts.attachments = 1;
    facts.video_facts.data.others = 1;
    facts.tags.push(("composer".into(), "x".into()));
    assert_eq!(work(&facts).0.lost, []);
    facts.video_facts.other_videos = 1;
    assert_eq!(work(&facts).0.lost, [Loss::OtherVideos]);
}

#[test]
fn what_cannot_be_read_as_a_picture_is_not_offered() {
    let not_offered = Refusal::NotOffered(Format::Gif);
    let mut facts = film();
    facts.media.video = None;
    assert_eq!(refusal(&facts), not_offered);
    let mut facts = film();
    facts.video_facts.extension = "insv".into();
    assert_eq!(refusal(&facts), Refusal::Camera360);
    let choice = Choice {
        format: Format::Gif,
        quality: Quality::High,
    };
    let without = Capabilities::default();
    let planned = plan_media(&film(), choice, &without, &AMF, None);
    assert_eq!(planned, Plan::Refuse(not_offered));
}
