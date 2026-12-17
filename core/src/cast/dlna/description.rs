//! UPnP device description: names, identity and the control URLs of the services we use.

use std::time::Duration;

use super::{DlnaError, Result, http_client, xml};
use crate::cast::DeviceProfile;

/// A service with its absolute control URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInfo {
    /// Full service type as advertised, e.g. `urn:schemas-upnp-org:service:AVTransport:1`.
    pub service_type: String,
    /// Control URL, already resolved against `URLBase` or the description location.
    pub control_url: String,
}

/// What a renderer says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RendererInfo {
    /// URL the description was fetched from.
    pub location: String,
    /// `SERVER` header of the discovery answer (empty when unknown).
    pub server: String,
    pub friendly_name: String,
    pub manufacturer: String,
    pub model_name: String,
    pub model_number: String,
    pub model_description: String,
    pub udn: String,
    pub url_base: Option<String>,
    pub av_transport: ServiceInfo,
    pub rendering_control: Option<ServiceInfo>,
    pub connection_manager: Option<ServiceInfo>,
}

impl RendererInfo {
    /// What the renderer can play, from its `Sink` list (`GetProtocolInfo`) and the per-brand table.
    pub fn profile(&self, sink: &str) -> DeviceProfile {
        DeviceProfile::for_model(&self.manufacturer, &self.model_name, &self.model_description, &self.server, sink)
    }
}

/// Resolves a (possibly relative) URL against a base URL.
pub fn resolve_url(base: &str, reference: &str) -> String {
    let reference = reference.trim();
    let lower = reference.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return reference.to_string();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let auth_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    let authority = &base[..auth_end];
    if reference.starts_with('/') {
        return format!("{authority}{reference}");
    }
    let path = base[auth_end..].split(['?', '#']).next().unwrap_or("");
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let dir = if dir.is_empty() { "/" } else { dir };
    format!("{authority}{dir}{reference}")
}

/// Parses a device description fetched from `location`.
pub fn parse(xml_text: &str, location: &str, server: &str) -> Result<RendererInfo> {
    let device = xml::first(xml_text, "device").ok_or_else(|| DlnaError::Parse("no <device> in the description".into()))?;
    let get = |name: &str| xml::text(device, name).unwrap_or_default();
    let url_base = xml::text(xml_text, "URLBase").filter(|s| !s.is_empty());
    let base = url_base.as_deref().unwrap_or(location);
    let services: Vec<ServiceInfo> = xml::elements(device, "service")
        .into_iter()
        .filter_map(|s| {
            let service_type = xml::text(s, "serviceType")?;
            let control = xml::text(s, "controlURL").filter(|c| !c.is_empty())?;
            Some(ServiceInfo { service_type, control_url: resolve_url(base, &control) })
        })
        .collect();
    let find = |kind: &str| services.iter().find(|s| s.service_type.contains(&format!(":service:{kind}:"))).cloned();
    Ok(RendererInfo {
        location: location.to_string(),
        server: server.to_string(),
        friendly_name: get("friendlyName"),
        manufacturer: get("manufacturer"),
        model_name: get("modelName"),
        model_number: get("modelNumber"),
        model_description: get("modelDescription"),
        udn: get("UDN"),
        url_base,
        av_transport: find("AVTransport").ok_or_else(|| DlnaError::Parse("the device has no AVTransport service".into()))?,
        rendering_control: find("RenderingControl"),
        connection_manager: find("ConnectionManager"),
    })
}

/// Downloads and parses the description at `location`.
pub fn fetch(location: &str, server: &str, timeout: Duration) -> Result<RendererInfo> {
    let resp = http_client::get(location, timeout)?;
    if resp.status != 200 {
        return Err(DlnaError::Http { status: resp.status });
    }
    parse(&resp.text(), location, server)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LG: &str = include_str!("../../../tests/fixtures/dlna/description.xml");

    #[test]
    fn parses_the_lg_fixture() {
        let i = parse(LG, "http://192.168.50.9:1819/", "Linux/4.4 UPnP/1.0 webOS/4.0").unwrap();
        assert_eq!(i.friendly_name, "tele lg");
        assert_eq!(i.manufacturer, "LG Electronics.");
        assert_eq!(i.model_name, "LG TV");
        assert_eq!(i.model_number, "1.0");
        assert_eq!(i.model_description, "LG WebOSTV DMRplus");
        assert_eq!(i.udn, "uuid:00000000-0000-4000-8000-000000000001");
        assert_eq!(i.url_base, None);
        assert_eq!(i.av_transport.service_type, "urn:schemas-upnp-org:service:AVTransport:1");
        assert_eq!(i.av_transport.control_url, "http://192.168.50.9:1819/AVTransport/00000000-0000-4000-8000-000000000001/control.xml");
        assert!(i.rendering_control.unwrap().control_url.ends_with("/RenderingControl/00000000-0000-4000-8000-000000000001/control.xml"));
        assert!(i.connection_manager.unwrap().control_url.starts_with("http://192.168.50.9:1819/ConnectionManager/"));
    }

    #[test]
    fn profile_uses_the_lg_table() {
        let i = parse(LG, "http://192.168.50.9:1819/", "Linux/4.4 UPnP/1.0 webOS/4.0").unwrap();
        let p = i.profile("http-get:*:video/mp4:*");
        assert!(p.audio.contains(&crate::cast::AudioCodec::Dts), "{p:?}");
    }

    #[test]
    fn url_resolution() {
        let loc = "http://10.0.0.5:8080/dev/desc.xml?x=1";
        assert_eq!(resolve_url(loc, "http://other:1/c"), "http://other:1/c");
        assert_eq!(resolve_url(loc, "/ctl"), "http://10.0.0.5:8080/ctl");
        assert_eq!(resolve_url(loc, "ctl"), "http://10.0.0.5:8080/dev/ctl");
        assert_eq!(resolve_url("http://10.0.0.5:8080", "ctl"), "http://10.0.0.5:8080/ctl");
        assert_eq!(resolve_url("http://10.0.0.5/", "ctl"), "http://10.0.0.5/ctl");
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
        assert_eq!(i.av_transport.control_url, "http://192.168.1.2:49152/_urn:av/control");
        assert_eq!(i.rendering_control.unwrap().control_url, "http://abs/rc");
        assert!(i.connection_manager.is_none());
    }

    #[test]
    fn missing_pieces_are_errors() {
        assert!(matches!(parse("<root/>", "http://x/", ""), Err(DlnaError::Parse(_))));
        assert!(matches!(parse("<root><device></device></root>", "http://x/", ""), Err(DlnaError::Parse(_))));
    }
}
