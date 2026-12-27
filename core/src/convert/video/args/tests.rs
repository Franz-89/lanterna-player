use super::*;
use crate::cast::media::{AudioCodec, Container, Hdr, SubCodec, VideoCodec};
use crate::convert::plan::{Lane, Plan, Task, Work, plan_media};
use crate::convert::read::{Cover, DolbyVision, MediaFacts};
use crate::convert::video::tests::{
    AMF, MF, NONE, add_sound, add_subtitles, caps, film, of_codec, of_size, picture, streams, work,
};
use crate::convert::{Choice, Quality, Size};
use crate::media::encoders::{EncoderCaps, HwSupport};

fn plan(facts: &MediaFacts, format: Format, quality: Quality, encoders: &EncoderCaps) -> VideoPlan {
    streams(&work(facts, format, quality, encoders)).clone()
}

/// The arguments before and after the input, each in one line.
fn lines(plan: &VideoPlan, host: Host, on_card: bool) -> (String, String) {
    let args = args(plan, host, on_card, false, &[]);
    let line = |args: Vec<OsString>| {
        let words: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        format!(" {} ", words.join(" "))
    };
    (line(args.input), line(args.output))
}

fn output(facts: &MediaFacts, format: Format, quality: Quality, encoders: &EncoderCaps) -> String {
    lines(
        &plan(facts, format, quality, encoders),
        Host::Windows,
        false,
    )
    .1
}

#[track_caller]
fn has(line: &str, parts: &[&str]) {
    for part in parts {
        assert!(line.contains(&format!(" {part} ")), "no `{part}` in:{line}");
    }
}

#[test]
fn a_copy_takes_every_stream_by_its_number() {
    let mut facts = of_codec(VideoCodec::Hevc);
    add_sound(&mut facts, AudioCodec::Ac3, "ac3");
    add_subtitles(&mut facts, SubCodec::Ass);
    add_subtitles(&mut facts, SubCodec::Srt);
    let line = output(&facts, Format::Mp4, Quality::High, &AMF);
    has(
        &line,
        &[
            "-map 0:0 -map 0:1 -map 0:2 -map 0:10 -map 0:11",
            "-c:v:0 copy -tag:v:0 hvc1",
            "-c:a:0 copy -c:a:1 copy",
            "-c:s:0 mov_text -c:s:1 mov_text",
            "-movflags +faststart -f mp4",
        ],
    );
    assert!(
        !line.contains("0:t?") && !line.contains("-strict"),
        "{line}"
    );
    let line = output(&facts, Format::Mkv, Quality::High, &AMF);
    has(
        &line,
        &[
            "-map 0:t? -c:t copy",
            "-c:s:0 copy -c:s:1 copy",
            "-f matroska",
        ],
    );
    assert!(
        !line.contains("hvc1") && !line.contains("faststart"),
        "{line}"
    );
    has(
        &output(&facts, Format::Mov, Quality::High, &AMF),
        &["-tag:v:0 hvc1", "-movflags +faststart -f mov"],
    );
}

#[test]
fn a_copy_from_avi_is_given_times() {
    let mut facts = of_codec(VideoCodec::Other("mpeg4".into()));
    facts.media.container = Container::Avi;
    let (input, _) = lines(
        &plan(&facts, Format::Mkv, Quality::High, &AMF),
        Host::Windows,
        false,
    );
    assert_eq!(input, " -fflags +genpts ");
    let (input, _) = lines(
        &plan(&facts, Format::Mkv, Quality::Medium, &AMF),
        Host::Windows,
        false,
    );
    assert_eq!(input, "  ");
}

#[test]
fn marks_that_mp4_writes_only_when_asked() {
    let mut sphere = film();
    sphere.video_facts.spherical = true;
    let mut dolby = of_codec(VideoCodec::Hevc);
    picture(&mut dolby).hdr = Hdr::DolbyVision;
    dolby.video_facts.dolby_vision = Some(DolbyVision {
        profile: 8,
        has_base: true,
        sdr_base: false,
        compatibility: None,
    });
    for facts in [&sphere, &dolby] {
        let line = output(facts, Format::Mp4, Quality::High, &AMF);
        has(&line, &["-strict unofficial"]);
        let line = output(facts, Format::Mkv, Quality::High, &AMF);
        assert!(!line.contains("-strict"), "{line}");
    }
    // The data is dropped by an encode, and there is nothing to ask for.
    let line = output(&dolby, Format::Mp4, Quality::Medium, &AMF);
    assert!(!line.contains("-strict"), "{line}");
}

#[test]
fn an_encoded_picture_is_made_even_and_keeps_its_times() {
    let mut facts = of_size(641, 359);
    let line = output(&facts, Format::Mp4, Quality::High, &AMF);
    has(
        &line,
        &[
            "-c:v:0 h264_amf",
            "-filter:v:0 bwdif=mode=send_frame:deint=interlaced,crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,format=nv12",
            "-fps_mode:v:0 vfr -enc_time_base:v:0 demux",
        ],
    );
    assert!(!line.contains("hvc1"), "{line}");
    facts.video_facts.interlaced = true;
    has(
        &output(&facts, Format::Mp4, Quality::High, &AMF),
        &["-filter:v:0 bwdif=mode=send_frame,crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,format=nv12"],
    );
    facts.video_facts.interlaced = false;
    has(
        &output(&facts, Format::Mp4, Quality::High, &MF),
        &[
            "-filter:v:0 bwdif=mode=send_frame:deint=interlaced,crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,scale=out_range=limited,format=nv12",
        ],
    );
    has(
        &output(&facts, Format::Mp4, Quality::High, &NONE),
        &[
            "-c:v:0 libsvtav1 -preset 8",
            "-filter:v:0 bwdif=mode=send_frame:deint=interlaced,crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,format=yuv420p10le",
            "-dolbyvision:v:0 0",
        ],
    );
}

/// Of the colours of HEVC, VideoToolbox drops those it has no name for. AMF writes them all, and the
/// filter that would write them again fails on what it is given of AMF.
#[test]
fn the_colours_of_hevc_are_written_again_only_after_video_toolbox() {
    let mut facts = of_size(4352, 576);
    facts.video_facts.colour = Colour {
        primaries: Some("film"),
        transfer: Some("bt470m"),
        ..Colour::default()
    };
    let mac = NONE.with(HwEncoder::VideoToolbox, HwSupport::FULL);
    let line = output(&facts, Format::Mp4, Quality::Small, &mac);
    let expected = "-bsf:v:0 hevc_metadata=colour_primaries=8:transfer_characteristics=4";
    has(&line, &["-c:v:0 hevc_videotoolbox", expected]);
    let line = output(&facts, Format::Mp4, Quality::Small, &AMF);
    has(&line, &["-c:v:0 hevc_amf"]);
    assert!(!line.contains("-bsf:v"), "{line}");
}

/// The scaler refuses frames whose names it does not know, whatever it is asked to do.
#[test]
fn the_colours_are_said_before_any_scaler() {
    let mut facts = film();
    facts.video_facts.colour = Colour {
        range: Some("pc"),
        primaries: Some("bt709"),
        transfer: Some("bt709"),
        ..Colour::default()
    };
    let said = "setparams=range=pc:color_primaries=bt709:color_trc=bt709";
    let line = output(&facts, Format::Mp4, Quality::Small, &MF);
    let limited = format!("{said},scale=out_range=limited,format=nv12 ");
    assert!(line.contains(&limited), "{line}");
    facts.video_facts.colour.rgb = true;
    let line = output(&facts, Format::Mp4, Quality::Small, &AMF);
    assert!(
        line.contains(&format!("{said},scale=out_color_matrix=")),
        "{line}"
    );
    assert!(line.contains(":out_range=tv,format=nv12"), "{line}");
}

#[test]
fn hdr_goes_to_ten_bits_of_hevc() {
    let mut facts = of_codec(VideoCodec::Vp9);
    picture(&mut facts).hdr = Hdr::Hdr10;
    picture(&mut facts).bit_depth = 10;
    has(
        &output(&facts, Format::Mp4, Quality::High, &AMF),
        &[
            "-c:v:0 hevc_amf",
            "-profile:v main10",
            "-filter:v:0 crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,format=p010le",
            "-tag:v:0 hvc1",
        ],
    );
}

#[test]
fn the_card_is_prepared_for_what_it_does() {
    let vaapi = EncoderCaps::linux(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
    let plan = plan(
        &of_codec(VideoCodec::Mpeg2),
        Format::Mp4,
        Quality::High,
        &vaapi,
    );
    let (input, output) = lines(&plan, Host::Linux, false);
    assert_eq!(input, " -init_hw_device vaapi=va -filter_hw_device va ");
    assert!(output.contains("format=nv12,hwupload "), "{output}");
    let (input, _) = lines(&plan, Host::Linux, true);
    has(&input, &["-init_hw_device vaapi=va", "-hwaccel vaapi"]);
    assert_eq!(input.matches("-init_hw_device").count(), 1);
}

#[test]
fn each_sound_track_has_its_own_arguments() {
    let mut facts = film();
    add_sound(&mut facts, AudioCodec::Vorbis, "vorbis");
    add_sound(&mut facts, AudioCodec::Ac3, "ac3");
    facts.media.audio[2].channels = 6;
    facts.audio[2].layout = Some("5.1(side)".into());
    let line = output(&facts, Format::Mp4, Quality::High, &AMF);
    has(
        &line,
        &["-c:a:0 copy", "-c:a:1 aac -b:a:1 256k", "-c:a:2 copy"],
    );
    let line = output(&facts, Format::WebM, Quality::Small, &AMF);
    has(
        &line,
        &[
            "-c:a:0 libopus -b:a:0 80k",
            "-c:a:2 libopus -b:a:2 240k -mapping_family:a:2 1",
        ],
    );
}

#[test]
fn the_cover_is_a_stream_of_mp4_and_a_file_of_matroska() {
    let mut facts = film();
    facts.cover = Some(Cover {
        bytes: None,
        stream: Some("0:3".into()),
        codec: "mjpeg".into(),
    });
    let mp4 = output(&facts, Format::Mp4, Quality::High, &AMF);
    has(
        &mp4,
        &[
            "-map 0:0 -map 0:3 -map 0:1",
            "-c:v:1 copy -disposition:v:1 attached_pic",
        ],
    );
    let plan = plan(&facts, Format::Mkv, Quality::High, &AMF);
    let without = lines(&plan, Host::Windows, false).1;
    assert!(
        !without.contains("0:3") && !without.contains("-attach"),
        "{without}"
    );
    let with = args(
        &plan,
        Host::Windows,
        false,
        false,
        &[("C:/t/cover.jpg", "image/jpeg")],
    );
    let with: Vec<_> = with.output.iter().map(|a| a.to_string_lossy()).collect();
    has(
        &format!(" {} ", with.join(" ")),
        &["-attach C:/t/cover.jpg -metadata:s:m:filename:cover.jpg mimetype=image/jpeg"],
    );
}

#[test]
fn the_card_reads_only_the_hevc_above_1080p_that_it_encodes() {
    let on_card = |codec, width, height, format, encoders: EncoderCaps| {
        let mut facts = of_codec(codec);
        picture(&mut facts).width = width;
        picture(&mut facts).height = height;
        decodes_on_card(&plan(&facts, format, Quality::Medium, &encoders))
    };
    use VideoCodec::{H264, Hevc};
    assert!(on_card(Hevc, 3840, 2160, Format::Mp4, AMF));
    assert!(on_card(Hevc, 2160, 3840, Format::Mkv, AMF));
    assert!(!on_card(Hevc, 1920, 1080, Format::Mp4, AMF));
    assert!(!on_card(H264, 3840, 2160, Format::Mp4, AMF));
    // The processor encodes these, and reads them too.
    assert!(!on_card(Hevc, 3840, 2160, Format::WebM, AMF));
    assert!(!on_card(Hevc, 3840, 2160, Format::Mp4, NONE));
    // Nor where it has hung, in this way of making the file or in the next.
    let mut facts = of_codec(Hevc);
    picture(&mut facts).width = 3840;
    picture(&mut facts).height = 2160;
    let mut large = plan(&facts, Format::Mp4, Quality::Medium, &AMF);
    let next = Work {
        lane: Lane::Hardware,
        lost: Vec::new(),
        seconds: None,
        whole: None,
        bytes: None,
        task: Task::Video(Box::new(large.clone())),
    };
    large.retry = Some(Box::new(next));
    large.spare_the_decoder();
    assert!(!decodes_on_card(&large));
    let Task::Video(next) = large.retry.unwrap().task else {
        panic!("not a video");
    };
    assert!(!decodes_on_card(&next));
}

#[test]
fn what_reads_on_the_card_is_said_before_the_input() {
    let plan = plan(&film(), Format::Mp4, Quality::Medium, &AMF);
    assert_eq!(lines(&plan, Host::Windows, true).0, " -hwaccel d3d11va ");
    assert_eq!(lines(&plan, Host::Windows, false).0, "  ");
}

fn filters_of(facts: &MediaFacts, size: Size, encoders: &EncoderCaps) -> String {
    let choice = Choice {
        format: Format::Mp4,
        quality: Quality::Medium,
        size,
    };
    let Plan::Work(work) = plan_media(facts, choice, &caps(), encoders, None) else {
        panic!("no work");
    };
    let line = lines(streams(&work), Host::Windows, false).1;
    let filters = line.split(" -filter:v:0 ").nth(1).expect("filters");
    filters.split(' ').next().unwrap().to_owned()
}

#[test]
fn the_picture_is_scaled_after_its_colours_and_before_its_pixels() {
    let mut facts = of_size(3840, 2160);
    facts.video_facts.interlaced = true;
    facts.video_facts.rotation = 90;
    facts.video_facts.colour.range = Some("tv");
    assert_eq!(
        filters_of(&facts, Size::FullHd, &MF),
        "bwdif=mode=send_frame,transpose=clock,crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0,\
         setparams=range=tv,\
         scale=w='max(2,round(iw*1920/7680)*2)':h='max(2,round(ih*1920/7680)*2)'\
         :flags=lanczos+accurate_rnd+full_chroma_int,\
         setsar=r='if(lt(abs(sar-1),0.01),1,sar)':max=65535,\
         scale=out_range=limited,format=nv12"
    );
}

#[test]
fn without_a_smaller_size_the_arguments_are_those_of_the_source() {
    let mut facts = film();
    facts.video_facts.colour.range = Some("tv");
    for encoders in [&AMF, &MF, &NONE] {
        let original = filters_of(&facts, Size::Original, encoders);
        assert!(!original.contains("scale=w"), "{original}");
        assert_eq!(filters_of(&facts, Size::FullHd, encoders), original);
    }
}

#[test]
fn the_matrix_of_rgb_is_that_of_the_new_size() {
    let mut facts = film();
    facts.video_facts.colour.rgb = true;
    let said = |size| filters_of(&facts, size, &AMF);
    assert!(said(Size::Original).contains("out_color_matrix=bt709"));
    assert!(said(Size::Custom(640)).contains("out_color_matrix=smpte170m"));
}

#[test]
fn a_sphere_is_made_smaller_under_a_piece_of_itself_which_keeps_its_mark() {
    let mut facts = of_size(3840, 1920);
    facts.video_facts.spherical = true;
    let said = filters_of(&facts, Size::FullHd, &AMF);
    assert!(
        said.ends_with(
            "format=yuv420p,split[large][copy];[copy]\
             scale=w='max(2,round(iw*1920/7680)*2)':h='max(2,round(ih*1920/7680)*2)'\
             :flags=lanczos+accurate_rnd+full_chroma_int[small];\
             [large]crop=w='max(2,round(iw*1920/7680)*2)':h='max(2,round(ih*1920/7680)*2)':x=0:y=0[under];\
             [under][small]overlay=format=yuv420,format=nv12"
        ),
        "{said}"
    );
    // Not made smaller, it is as before.
    assert_eq!(
        filters_of(&facts, Size::Uhd, &AMF),
        filters_of(&facts, Size::Original, &AMF)
    );
}

/// The filters see a turned picture upright, so no side of it is given by the sizes the file holds.
#[test]
fn the_piece_a_turned_sphere_is_laid_over_has_the_sides_of_what_the_filters_see() {
    let mut facts = of_size(3840, 1920);
    facts.video_facts.spherical = true;
    let flat = filters_of(&facts, Size::Custom(320), &AMF);
    for rotation in [90, 270] {
        facts.video_facts.rotation = rotation;
        let said = filters_of(&facts, Size::Custom(320), &AMF);
        let crop = "crop=w='max(2,round(iw*320/7680)*2)':h='max(2,round(ih*320/7680)*2)':x=0:y=0";
        assert!(said.contains(crop) && flat.contains(crop), "{said}");
    }
}
