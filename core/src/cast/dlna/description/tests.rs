use super::*;

const LG: &str = include_str!("../../../../tests/fixtures/dlna/description.xml");

#[test]
fn parses_the_lg_fixture() {
    let i = parse(
        LG,
        "http://192.168.50.9:1819/",
        "Linux/4.4 UPnP/1.0 webOS/4.0",
    )
    .unwrap();
    assert_eq!(i.friendly_name, "tele lg");
    assert_eq!(i.manufacturer, "LG Electronics.");
    assert_eq!(i.model_name, "LG TV");
    assert_eq!(i.model_number, "1.0");
    assert_eq!(i.model_description, "LG WebOSTV DMRplus");
    assert_eq!(i.udn, "uuid:00000000-0000-4000-8000-000000000001");
    assert_eq!(i.url_base, None);
    assert_eq!(
        i.av_transport.service_type,
        "urn:schemas-upnp-org:service:AVTransport:1"
    );
    assert_eq!(
        i.av_transport.control_url,
        "http://192.168.50.9:1819/AVTransport/00000000-0000-4000-8000-000000000001/control.xml"
    );
    assert!(
        i.rendering_control
            .unwrap()
            .control_url
            .ends_with("/RenderingControl/00000000-0000-4000-8000-000000000001/control.xml")
    );
    assert!(
        i.connection_manager
            .unwrap()
            .control_url
            .starts_with("http://192.168.50.9:1819/ConnectionManager/")
    );
}

#[test]
fn profile_uses_the_lg_table() {
    let i = parse(
        LG,
        "http://192.168.50.9:1819/",
        "Linux/4.4 UPnP/1.0 webOS/4.0",
    )
    .unwrap();
    let p = i.profile("http-get:*:video/mp4:*");
    assert!(p.audio.contains(&crate::cast::AudioCodec::Dts), "{p:?}");
}

#[test]
fn url_resolution() {
    let loc = "http://10.0.0.5:8080/dev/desc.xml?x=1";
    assert_eq!(resolve_url(loc, "http://other:1/c"), "http://other:1/c");
    assert_eq!(resolve_url(loc, "/ctl"), "http://10.0.0.5:8080/ctl");
    assert_eq!(resolve_url(loc, "ctl"), "http://10.0.0.5:8080/dev/ctl");
    assert_eq!(
        resolve_url("http://10.0.0.5:8080", "ctl"),
        "http://10.0.0.5:8080/ctl"
    );
    assert_eq!(
        resolve_url("http://10.0.0.5/", "ctl"),
        "http://10.0.0.5/ctl"
    );
}

#[test]
fn url_base_wins_over_location() {
    let xml = r#"<root><URLBase>http://192.168.1.2:49152/</URLBase><device><friendlyName>X &amp; Y</friendlyName><serviceList>
        <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>_urn:av/control</controlURL></service>
        <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>http://abs/rc</controlURL></service>
        </serviceList></device></root>"#;
    let i = parse(xml, "http://192.168.1.2:80/desc.xml", "").unwrap();
    assert_eq!(i.friendly_name, "X & Y");
    assert_eq!(i.url_base.as_deref(), Some("http://192.168.1.2:49152/"));
    assert_eq!(
        i.av_transport.control_url,
        "http://192.168.1.2:49152/_urn:av/control"
    );
    assert_eq!(i.rendering_control.unwrap().control_url, "http://abs/rc");
    assert!(i.connection_manager.is_none());
}

#[test]
fn missing_pieces_are_errors() {
    assert!(matches!(
        parse("<root/>", "http://x/", ""),
        Err(DlnaError::Parse(_))
    ));
    assert!(matches!(
        parse("<root><device></device></root>", "http://x/", ""),
        Err(DlnaError::Parse(_))
    ));
}
