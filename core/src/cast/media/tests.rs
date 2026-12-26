use super::*;

fn map(items: Vec<(&str, MpvNode)>) -> MpvNode {
    MpvNode::Map(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn s(v: &str) -> MpvNode {
    MpvNode::String(v.into())
}

#[test]
fn container_names() {
    assert_eq!(container_from_format("matroska,webm"), Container::Matroska);
    assert_eq!(
        container_from_format("mov,mp4,m4a,3gp,3g2,mj2"),
        Container::Mp4
    );
    assert_eq!(container_from_format("mkv"), Container::Matroska);
    assert_eq!(container_from_format("mpegts"), Container::MpegTs);
    // Names mpv 0.42 reports for audio files.
    assert_eq!(container_from_format("mp3"), Container::Mp3);
    assert_eq!(container_from_format("flac"), Container::Flac);
    assert_eq!(container_from_format("ogg"), Container::Ogg);
    assert_eq!(container_from_format("wav"), Container::Wav);
    assert_eq!(container_from_format("aac"), Container::Aac);
    assert_eq!(
        container_from_format("aiff"),
        Container::Other("aiff".into())
    );
    assert_eq!(container_from_format("xyz"), Container::Other("xyz".into()));
}

#[test]
fn only_wmv9_counts_as_wmv() {
    assert_eq!(video_codec("wmv3"), VideoCodec::Wmv);
    assert_eq!(video_codec("wmv2"), VideoCodec::Other("wmv2".into()));
    assert_eq!(video_codec("wmv1"), VideoCodec::Other("wmv1".into()));
}

#[test]
fn pixel_format_bit_depth() {
    assert_eq!(bit_depth_from_pixel_format("yuv420p"), 8);
    assert_eq!(bit_depth_from_pixel_format("yuv420p10"), 10);
    assert_eq!(bit_depth_from_pixel_format("yuv420p10le"), 10);
    assert_eq!(bit_depth_from_pixel_format("p010"), 10);
    assert_eq!(bit_depth_from_pixel_format("nv12"), 8);
    assert_eq!(bit_depth_from_pixel_format("d3d11"), 8);
}

#[test]
fn parses_a_track_list() {
    let list = MpvNode::Array(vec![
        map(vec![
            ("type", s("video")),
            ("id", MpvNode::Int(1)),
            ("ff-index", MpvNode::Int(0)),
            ("codec", s("hevc")),
            ("codec-profile", s("Main 10")),
            ("demux-w", MpvNode::Int(3840)),
            ("demux-h", MpvNode::Int(2160)),
            ("demux-fps", MpvNode::Double(23.976)),
        ]),
        map(vec![
            ("type", s("video")),
            ("id", MpvNode::Int(2)),
            ("codec", s("mjpeg")),
            ("albumart", MpvNode::Flag(true)),
        ]),
        map(vec![
            ("type", s("audio")),
            ("id", MpvNode::Int(1)),
            ("codec", s("dts")),
            ("codec-profile", s("DTS-HD MA")),
            ("demux-channel-count", MpvNode::Int(6)),
            ("default", MpvNode::Flag(true)),
        ]),
        map(vec![
            ("type", s("audio")),
            ("id", MpvNode::Int(2)),
            ("ff-index", MpvNode::Int(2)),
            ("codec", s("aac")),
            ("demux-channel-count", MpvNode::Int(2)),
        ]),
        map(vec![
            ("type", s("sub")),
            ("id", MpvNode::Int(1)),
            ("ff-index", MpvNode::Int(3)),
            ("codec", s("hdmv_pgs_subtitle")),
        ]),
        map(vec![
            ("type", s("sub")),
            ("id", MpvNode::Int(2)),
            ("codec", s("subrip")),
            ("external", MpvNode::Flag(true)),
            ("external-filename", s("C:/m/movie.srt")),
            ("default", MpvNode::Flag(true)),
        ]),
        map(vec![("type", s("weird")), ("id", MpvNode::Int(9))]),
    ]);
    let m = CastMedia::from_mpv(
        "matroska,webm",
        Some(120.0),
        &list,
        Some("yuv420p10"),
        Some("pq"),
    );
    assert_eq!(m.container, Container::Matroska);
    assert_eq!(m.duration, Some(120.0));
    let v = m.video.unwrap();
    assert_eq!(
        (v.codec, v.bit_depth, v.width, v.height, v.hdr),
        (VideoCodec::Hevc, 10, 3840, 2160, Hdr::Hdr10)
    );
    assert_eq!(v.profile.as_deref(), Some("Main 10"));
    assert_eq!(m.audio.len(), 2);
    assert_eq!(
        (
            m.audio[0].codec.clone(),
            m.audio[0].channels,
            m.audio[0].default
        ),
        (AudioCodec::DtsHd, 6, true)
    );
    assert_eq!(m.audio[1].codec, AudioCodec::Aac);
    assert_eq!(
        (v.ff_index, m.audio[0].ff_index, m.audio[1].ff_index),
        (Some(0), None, Some(2))
    );
    assert_eq!(
        (m.subtitles[0].ff_index, m.subtitles[1].ff_index),
        (Some(3), None)
    );
    assert!(m.subtitles[0].is_image() && !m.subtitles[0].is_text());
    assert!(m.subtitles[1].is_text() && m.subtitles[1].external);
    assert_eq!(
        m.subtitles[1].external_path.as_deref(),
        Some(std::path::Path::new("C:/m/movie.srt"))
    );
}

#[test]
fn detects_dolby_vision_hlg_and_empty_lists() {
    let list = MpvNode::Array(vec![map(vec![
        ("type", s("video")),
        ("id", MpvNode::Int(1)),
        ("codec", s("hevc")),
        ("dolby-vision-profile", MpvNode::Int(8)),
    ])]);
    assert_eq!(
        CastMedia::from_mpv("mov,mp4", None, &list, None, Some("pq"))
            .video
            .unwrap()
            .hdr,
        Hdr::DolbyVision
    );
    let list = MpvNode::Array(vec![map(vec![
        ("type", s("video")),
        ("id", MpvNode::Int(1)),
        ("codec", s("hevc")),
    ])]);
    assert_eq!(
        CastMedia::from_mpv("mov,mp4", None, &list, None, Some("hlg"))
            .video
            .unwrap()
            .hdr,
        Hdr::Hlg
    );
    let m = CastMedia::from_mpv("mp3", None, &MpvNode::None, None, None);
    assert!(m.video.is_none() && m.audio.is_empty() && m.subtitles.is_empty());
}

/// The name mpv has for the WebVTT of WebM and of Matroska.
#[test]
fn the_webvtt_of_webm_and_matroska_is_webvtt() {
    for name in ["webvtt", "webvtt-webm"] {
        assert_eq!(sub_codec(name), SubCodec::WebVtt, "{name}");
    }
}
