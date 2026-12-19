use super::*;

/// Trimmed `GetProtocolInfo` Sink of an LG OLED55C31LA (webOS 23), one entry per `,`.
pub(crate) const LG_SINK: &str = "http-get:*:audio/L16;rate=44100;channels=2:DLNA.ORG_PN=LPCM,\
http-get:*:audio/mpeg:DLNA.ORG_PN=MP3,http-get:*:image/jpeg:DLNA.ORG_PN=JPEG_SM,\
http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_BL_CIF15_AAC_520,http-get:*:video/mpeg:DLNA.ORG_PN=MPEG_PS_PAL,\
http-get:*:video/vnd.dlna.mpeg-tts:DLNA.ORG_PN=MPEG_TS_HD_KO,http-get:*:video/mpeg:DLNA.ORG_PN=MPEG_TS_HD_KO_ISO,\
http-get:*:video/x-ms-wmv:DLNA.ORG_PN=WMVHIGH_FULL,http-get:*:audio/x-ms-wma:DLNA.ORG_PN=WMAFULL,\
http-get:*:audio/vnd.dlna.adts:DLNA.ORG_PN=AAC_ADTS_320,http-get:*:audio/mp4:DLNA.ORG_PN=AAC_ISO_320,\
http-get:*:audio/mp3:*,http-get:*:audio/flac:*,http-get:*:audio/x-flac:*,http-get:*:audio/wav:*,\
http-get:*:video/x-ms-asf:*,http-get:*:video/x-ms-avi:*,http-get:*:video/mpeg:*,http-get:*:video/avi:*,\
http-get:*:video/mp4:*,http-get:*:video/x-matroska:*,http-get:*:audio/x-ogg:*,http-get:*:video/mp2t:*,\
http-get:*:video/x-msvideo:*,http-get:*:video/vnd.dlna.mpeg-tts:DLNA.ORG_PN=AVC_TS_NA_T";

pub(crate) fn lg() -> DeviceProfile {
    DeviceProfile::for_model(
        "LG Electronics",
        "OLED55C31LA",
        "LG webOSTV DLNA",
        "Linux/4.4 UPnP/1.0 webOS/4.0",
        LG_SINK,
    )
}

#[test]
fn protocol_info_profile_is_conservative() {
    let p = DeviceProfile::from_protocol_info(LG_SINK);
    for c in [
        Container::Mp4,
        Container::Matroska,
        Container::MpegTs,
        Container::Avi,
        Container::Asf,
        Container::Mpeg,
    ] {
        assert!(p.containers.contains(&c), "{c:?}");
    }
    assert!(!p.containers.contains(&Container::WebM));
    assert!(
        p.audio.contains(&AudioCodec::Aac)
            && p.audio.contains(&AudioCodec::Mp3)
            && p.audio.contains(&AudioCodec::Ac3)
    );
    assert!(!p.audio.contains(&AudioCodec::Dts));
    assert_eq!(p.video.len(), 1);
    assert_eq!(
        (
            p.video[0].max_width,
            p.video[0].max_height,
            p.video[0].max_bit_depth
        ),
        (1920, 1080, 8)
    );
    assert_eq!(p.remux_container, Container::MpegTs);
    assert_eq!(p.max_channels, 6);
}

#[test]
fn protocol_info_audio_mime_types_give_audio_containers() {
    for (mime, c) in [
        ("audio/mpeg", Container::Mp3),
        ("audio/mp3", Container::Mp3),
        ("audio/mpeg3", Container::Mp3),
        ("audio/x-flac", Container::Flac),
        ("audio/flac", Container::Flac),
        ("audio/wav", Container::Wav),
        ("audio/x-wav", Container::Wav),
        ("audio/L16;rate=44100;channels=2", Container::Wav),
        ("audio/vnd.dlna.adts", Container::Aac),
        ("audio/mp4", Container::Mp4),
        ("audio/x-ogg", Container::Ogg),
        ("audio/x-ms-wma", Container::Asf),
        ("audio/wma", Container::Asf),
    ] {
        let p = DeviceProfile::from_protocol_info(&format!("http-get:*:{mime}:*"));
        assert!(p.containers.contains(&c), "{mime} -> {c:?}");
    }
    let lg = DeviceProfile::from_protocol_info(LG_SINK);
    for c in [
        Container::Mp3,
        Container::Flac,
        Container::Wav,
        Container::Aac,
        Container::Ogg,
    ] {
        assert!(lg.containers.contains(&c), "{c:?}");
        assert!(super::tests::lg().containers.contains(&c), "table {c:?}");
    }
}

#[test]
fn protocol_info_without_ts_has_stereo_only() {
    let p = DeviceProfile::from_protocol_info("http-get:*:video/mp4:*,http-get:*:audio/mpeg:*");
    assert_eq!(p.max_channels, 2);
    assert!(!p.audio.contains(&AudioCodec::Ac3));
    assert!(DeviceProfile::from_protocol_info("").video.is_empty());
}

#[test]
fn lg_webos_profile_from_the_table() {
    let p = lg();
    assert!(p.containers.contains(&Container::Matroska) && p.containers.contains(&Container::WebM));
    assert!(p.audio.contains(&AudioCodec::Dts) && p.audio.contains(&AudioCodec::Eac3));
    let hevc = p.video_cap(&VideoCodec::Hevc).unwrap();
    assert_eq!((hevc.max_width, hevc.max_bit_depth), (3840, 10));
    assert!(hevc.hdr.contains(&Hdr::Hdr10) && hevc.hdr.contains(&Hdr::DolbyVision));
    assert!(!p.embedded_text_subs && p.external_srt && !p.hls);
    assert_eq!(p.max_channels, 6);
}

#[test]
fn lg_model_year_and_dts() {
    assert_eq!(lg_model_year("OLED55C31LA"), Some(2023));
    assert_eq!(lg_model_year("OLED65CXPUA"), Some(2020));
    assert_eq!(lg_model_year("OLED55C11LB"), Some(2021));
    assert_eq!(lg_model_year("OLED55C9PLA"), Some(2019));
    assert_eq!(lg_model_year("43UQ75006LF"), None);
    let old = DeviceProfile::for_model("LG Electronics", "OLED55C11LB", "LG webOSTV", "", LG_SINK);
    assert!(!old.audio.contains(&AudioCodec::Dts) && old.audio.contains(&AudioCodec::Ac3));
    let unknown_year = DeviceProfile::for_model(
        "LG Electronics Inc.",
        "43UQ75006LF",
        "LG webOSTV",
        "",
        LG_SINK,
    );
    assert!(unknown_year.audio.contains(&AudioCodec::Dts));
}

#[test]
fn unknown_models_get_the_protocol_info_profile() {
    let p = DeviceProfile::for_model("Acme", "TV-1", "Media renderer", "Linux", LG_SINK);
    assert_eq!(p, DeviceProfile::from_protocol_info(LG_SINK));
    let lg_no_webos = DeviceProfile::for_model("LG Electronics", "X", "Netcast", "", LG_SINK);
    assert_eq!(lg_no_webos, DeviceProfile::from_protocol_info(LG_SINK));
}
