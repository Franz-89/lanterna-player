use super::*;

const AVT: &str = "urn:schemas-upnp-org:service:AVTransport:1";

#[test]
fn envelope_escapes_arguments() {
    let e = build_envelope(
        AVT,
        "SetAVTransportURI",
        &[
            ("InstanceID", "0"),
            ("CurrentURI", "http://h/a?x=1&y=<2>"),
            ("CurrentURIMetaData", "<DIDL-Lite a=\"b\"/>"),
        ],
    );
    assert!(e.contains(&format!("<u:SetAVTransportURI xmlns:u=\"{AVT}\">")));
    assert!(e.contains("<InstanceID>0</InstanceID>"));
    assert!(e.contains("<CurrentURI>http://h/a?x=1&amp;y=&lt;2&gt;</CurrentURI>"));
    assert!(
        e.contains("<CurrentURIMetaData>&lt;DIDL-Lite a=&quot;b&quot;/&gt;</CurrentURIMetaData>")
    );
    assert!(e.ends_with("</u:SetAVTransportURI></s:Body></s:Envelope>"));
    assert!(
        build_envelope(AVT, "Stop", &[])
            .contains("<u:Stop xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\"></u:Stop>")
    );
}

#[test]
fn parses_real_responses() {
    let t = include_str!("../../../../tests/fixtures/dlna/transport_info.xml");
    let m = parse_response(200, t).unwrap();
    assert_eq!(m["CurrentTransportState"], "STOPPED");
    assert_eq!(m["CurrentTransportStatus"], "OK");
    assert_eq!(m["CurrentSpeed"], "1");
    let p = parse_response(
        200,
        include_str!("../../../../tests/fixtures/dlna/position_info.xml"),
    )
    .unwrap();
    assert_eq!(p["RelTime"], "00:00:00");
    assert_eq!(p["TrackDuration"], "00:03:00");
    assert_eq!(p["AbsTime"], "NOT_IMPLEMENTED");
    // Escaped metadata comes back unescaped.
    assert!(p["TrackMetaData"].starts_with("<DIDL-Lite xmlns="));
    assert!(p["TrackMetaData"].contains("<dc:title>Lanterna server: flusso</dc:title>"));
    let s = parse_response(
        200,
        include_str!("../../../../tests/fixtures/dlna/protocol_info.xml"),
    )
    .unwrap();
    assert!(s["Sink"].contains("http-get:*:audio/mpeg:DLNA.ORG_PN=MP3,"));
    assert_eq!(s["Source"], "");
}

#[test]
fn empty_response_has_no_arguments() {
    let x = format!(
        "<s:Envelope xmlns:s=\"x\"><s:Body><u:PlayResponse xmlns:u=\"{AVT}\"/></s:Body></s:Envelope>"
    );
    assert!(parse_response(200, &x).unwrap().is_empty());
}

#[test]
fn faults_become_typed_errors() {
    let f = "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>701</errorCode><errorDescription>Transition not available</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>";
    assert_eq!(
        parse_response(500, f),
        Err(DlnaError::Upnp {
            code: 701,
            description: "Transition not available".into()
        })
    );
    let bare = "<s:Envelope xmlns:s=\"x\"><s:Body><s:Fault><faultstring>boom</faultstring></s:Fault></s:Body></s:Envelope>";
    assert_eq!(
        parse_response(500, bare),
        Err(DlnaError::Upnp {
            code: 0,
            description: "boom".into()
        })
    );
}

#[test]
fn http_errors_without_fault() {
    assert_eq!(
        parse_response(404, "not found"),
        Err(DlnaError::Http { status: 404 })
    );
    assert!(matches!(
        parse_response(200, "garbage"),
        Err(DlnaError::Parse(_))
    ));
}
