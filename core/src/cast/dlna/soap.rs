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
    let (_, response) =
        top.ok_or_else(|| DlnaError::Parse("no SOAP body in the response".into()))?;
    Ok(xml::children(response)
        .into_iter()
        .map(|(k, v)| (k.to_string(), xml::text_of(v)))
        .collect())
}

fn parse_fault(fault: &str) -> DlnaError {
    match xml::text(fault, "errorCode").and_then(|c| c.parse::<u32>().ok()) {
        Some(code) => DlnaError::Upnp {
            code,
            description: xml::text(fault, "errorDescription").unwrap_or_default(),
        },
        None => DlnaError::Upnp {
            code: 0,
            description: xml::text(fault, "faultstring").unwrap_or_else(|| "SOAP fault".into()),
        },
    }
}

/// Calls `action` of `service_type` at `control_url` and returns its output arguments.
pub fn call(
    control_url: &str,
    service_type: &str,
    action: &str,
    args: &[(&str, &str)],
    timeout: Duration,
) -> Result<HashMap<String, String>> {
    let body = build_envelope(service_type, action, args);
    let soap_action = format!("\"{service_type}#{action}\"");
    log::debug!("soap {action} -> {control_url}");
    let resp = http_client::post(
        control_url,
        &[
            ("Content-Type", "text/xml; charset=\"utf-8\""),
            ("SOAPAction", &soap_action),
        ],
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
mod tests;
