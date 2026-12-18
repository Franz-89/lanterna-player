//! SOAP calls to UPnP services.

use std::collections::HashMap;
use std::time::Duration;

use super::{DlnaError, Result, http_client, xml};

/// The request body of an action. Argument values are XML-escaped here, so pass them raw (a DIDL-Lite
/// string goes in as it is and ends up escaped a second time on the wire, which is what UPnP wants).
pub fn build_envelope(service_type: &str, action: &str, args: &[(&str, &str)]) -> String {
    let mut body = String::new();
    for (name, value) in args {
        body.push_str(&format!("<{name}>{}</{name}>", xml::escape(value)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
         <u:{action} xmlns:u=\"{service_type}\">{body}</u:{action}></s:Body></s:Envelope>"
    )
}

/// Turns an HTTP status and body into the output arguments (values unescaped) or a typed error.
pub fn parse_response(status: u16, body: &str) -> Result<HashMap<String, String>> {
    let top = xml::first(body, "Body").and_then(|b| xml::children(b).into_iter().next());
    if let Some(("Fault", fault)) = top {
        return Err(parse_fault(fault));
    }
    if !(200..300).contains(&status) {
        return Err(DlnaError::Http { status });
    }
    let (_, response) = top.ok_or_else(|| DlnaError::Parse("no SOAP body in the response".into()))?;
    Ok(xml::children(response).into_iter().map(|(k, v)| (k.to_string(), xml::text_of(v))).collect())
}

fn parse_fault(fault: &str) -> DlnaError {
    match xml::text(fault, "errorCode").and_then(|c| c.parse::<u32>().ok()) {
        Some(code) => {
            DlnaError::Upnp { code, description: xml::text(fault, "errorDescription").unwrap_or_default() }
        }
        None => DlnaError::Upnp { code: 0, description: xml::text(fault, "faultstring").unwrap_or_else(|| "SOAP fault".into()) },
    }
}

/// Calls `action` of `service_type` at `control_url` and returns its output arguments.
pub fn call(control_url: &str, service_type: &str, action: &str, args: &[(&str, &str)], timeout: Duration) -> Result<HashMap<String, String>> {
    let body = build_envelope(service_type, action, args);
    let soap_action = format!("\"{service_type}#{action}\"");
    log::debug!("soap {action} -> {control_url}");
    let resp = http_client::post(
        control_url,
        &[("Content-Type", "text/xml; charset=\"utf-8\""), ("SOAPAction", &soap_action)],
        body.as_bytes(),
        timeout,
    )?;
    let out = parse_response(resp.status, &resp.text());
    if let Err(e) = &out {
        log::debug!("soap {action} failed: {e}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AVT: &str = "urn:schemas-upnp-org:service:AVTransport:1";

    #[test]
    fn envelope_escapes_arguments() {
        let e = build_envelope(AVT, "SetAVTransportURI", &[("InstanceID", "0"), ("CurrentURI", "http://h/a?x=1&y=<2>"), ("CurrentURIMetaData", "<DIDL-Lite a=\"b\"/>")]);
        assert!(e.contains(&format!("<u:SetAVTransportURI xmlns:u=\"{AVT}\">")));
        assert!(e.contains("<InstanceID>0</InstanceID>"));
        assert!(e.contains("<CurrentURI>http://h/a?x=1&amp;y=&lt;2&gt;</CurrentURI>"));
        assert!(e.contains("<CurrentURIMetaData>&lt;DIDL-Lite a=&quot;b&quot;/&gt;</CurrentURIMetaData>"));
        assert!(e.ends_with("</u:SetAVTransportURI></s:Body></s:Envelope>"));
        assert!(build_envelope(AVT, "Stop", &[]).contains("<u:Stop xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\"></u:Stop>"));
    }

    #[test]
    fn parses_real_responses() {
        let t = include_str!("../../../tests/fixtures/dlna/transport_info.xml");
        let m = parse_response(200, t).unwrap();
        assert_eq!(m["CurrentTransportState"], "STOPPED");
        assert_eq!(m["CurrentTransportStatus"], "OK");
        assert_eq!(m["CurrentSpeed"], "1");
        let p = parse_response(200, include_str!("../../../tests/fixtures/dlna/position_info.xml")).unwrap();
        assert_eq!(p["RelTime"], "00:00:00");
        assert_eq!(p["TrackDuration"], "00:03:00");
        assert_eq!(p["AbsTime"], "NOT_IMPLEMENTED");
        // Escaped metadata comes back unescaped.
        assert!(p["TrackMetaData"].starts_with("<DIDL-Lite xmlns="));
        assert!(p["TrackMetaData"].contains("<dc:title>Lanterna server: flusso</dc:title>"));
        let s = parse_response(200, include_str!("../../../tests/fixtures/dlna/protocol_info.xml")).unwrap();
        assert!(s["Sink"].contains("http-get:*:audio/mpeg:DLNA.ORG_PN=MP3,"));
        assert_eq!(s["Source"], "");
    }

    #[test]
    fn empty_response_has_no_arguments() {
        let x = format!("<s:Envelope xmlns:s=\"x\"><s:Body><u:PlayResponse xmlns:u=\"{AVT}\"/></s:Body></s:Envelope>");
        assert!(parse_response(200, &x).unwrap().is_empty());
    }

    #[test]
    fn faults_become_typed_errors() {
        let f = "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>701</errorCode><errorDescription>Transition not available</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>";
        assert_eq!(parse_response(500, f), Err(DlnaError::Upnp { code: 701, description: "Transition not available".into() }));
        let bare = "<s:Envelope xmlns:s=\"x\"><s:Body><s:Fault><faultstring>boom</faultstring></s:Fault></s:Body></s:Envelope>";
        assert_eq!(parse_response(500, bare), Err(DlnaError::Upnp { code: 0, description: "boom".into() }));
    }

    #[test]
    fn http_errors_without_fault() {
        assert_eq!(parse_response(404, "not found"), Err(DlnaError::Http { status: 404 }));
        assert!(matches!(parse_response(200, "garbage"), Err(DlnaError::Parse(_))));
    }
}
