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
        <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>http://192.168.1.2:5000/rc</controlURL></service>
        </serviceList></device></root>"#;
    let i = parse(xml, "http://192.168.1.2:80/desc.xml", "").unwrap();
    assert_eq!(i.friendly_name, "X & Y");
    assert_eq!(i.url_base.as_deref(), Some("http://192.168.1.2:49152/"));
    assert_eq!(
        i.av_transport.control_url,
        "http://192.168.1.2:49152/_urn:av/control"
    );
    assert_eq!(
        i.rendering_control.unwrap().control_url,
        "http://192.168.1.2:5000/rc"
    );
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

#[test]
fn control_urls_on_another_host_are_dropped() {
    let xml = r#"<root><device><serviceList>
        <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/av</controlURL></service>
        <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>http://127.0.0.1:9000/rc</controlURL></service>
        <service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><controlURL>http://10.0.0.9:9000/cm</controlURL></service>
        </serviceList></device></root>"#;
    let i = parse(xml, "http://10.0.0.5:8080/d.xml", "").unwrap();
    assert_eq!(i.av_transport.control_url, "http://10.0.0.5:8080/av");
    assert!(i.rendering_control.is_none());
    assert!(i.connection_manager.is_none());
    // An AVTransport that points elsewhere leaves no usable renderer at all.
    let hostile = xml.replace("<controlURL>/av<", "<controlURL>http://127.0.0.1:1/av<");
    assert!(parse(&hostile, "http://10.0.0.5:8080/d.xml", "").is_err());
}

#[test]
fn url_host_reads_the_host_of_a_url() {
    assert_eq!(url_host("http://10.0.0.5:8080/a/b"), Some("10.0.0.5"));
    assert_eq!(url_host("http://10.0.0.5/"), Some("10.0.0.5"));
    assert_eq!(url_host("http://u:p@10.0.0.5:80/x"), Some("10.0.0.5"));
    assert_eq!(url_host("http://[fe80::1]:80/x"), Some("fe80::1"));
    assert_eq!(url_host("http://tv.local?x=1"), Some("tv.local"));
    assert_eq!(url_host("/relative"), None);
}
