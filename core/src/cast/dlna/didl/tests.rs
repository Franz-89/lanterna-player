use super::*;
use crate::cast::dlna::xml;

const FEATURES: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";

#[test]
fn minimal_video() {
    let d = build(&DidlItem::video(
        "Film",
        "http://h:1/m/1.mp4",
        "video/mp4",
        FEATURES,
    ));
    assert!(d.contains("<dc:title>Film</dc:title><upnp:class>object.item.videoItem</upnp:class>"));
    assert!(d.contains(&format!(
        "<res protocolInfo=\"http-get:*:video/mp4:{FEATURES}\">http://h:1/m/1.mp4</res>"
    )));
    assert!(
        !d.contains("duration")
            && !d.contains("size=")
            && !d.contains("albumArt")
            && !d.contains("CaptionInfo")
    );
    // Well formed enough for our own parser.
    assert_eq!(xml::text(&d, "title").as_deref(), Some("Film"));
}

#[test]
fn escapes_title_and_urls() {
    let d = build(&DidlItem::video(
        "Tom & \"Jerry\" <1>",
        "http://h/a?x=1&y=2",
        "video/mp4",
        "*",
    ));
    assert!(d.contains("<dc:title>Tom &amp; &quot;Jerry&quot; &lt;1&gt;</dc:title>"));
    assert!(d.contains(">http://h/a?x=1&amp;y=2</res>"));
    assert_eq!(
        xml::text(&d, "title").as_deref(),
        Some("Tom & \"Jerry\" <1>")
    );
}

#[test]
fn duration_size_and_audio_class() {
    let mut i = DidlItem::audio("Song", "http://h/s.flac", "audio/flac", "*");
    i.duration_secs = Some(215.25);
    i.size = Some(123456);
    let d = build(&i);
    assert!(d.contains("<upnp:class>object.item.audioItem.musicTrack</upnp:class>"));
    assert!(d.contains(
        "protocolInfo=\"http-get:*:audio/flac:*\" duration=\"0:03:35.250\" size=\"123456\">"
    ));
}

#[test]
fn subtitle_and_cover_variants() {
    let mut i = DidlItem::video("F", "http://h/f.mkv", "video/x-matroska", FEATURES);
    i.subtitle_url = Some("http://h/s.srt?a=1&b=2".into());
    i.album_art_url = Some("http://h/c.jpg".into());
    let d = build(&i);
    assert!(d.contains("<upnp:albumArtURI>http://h/c.jpg</upnp:albumArtURI>"));
    assert!(
        d.contains("<res protocolInfo=\"http-get:*:text/srt:*\">http://h/s.srt?a=1&amp;b=2</res>")
    );
    assert!(d.contains(
        "<sec:CaptionInfoEx sec:type=\"srt\">http://h/s.srt?a=1&amp;b=2</sec:CaptionInfoEx>"
    ));
    let only_cover = build(&DidlItem {
        subtitle_url: None,
        ..i
    });
    assert!(only_cover.contains("albumArtURI") && !only_cover.contains("srt"));
}
