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
        DeviceProfile::for_model(
            &self.manufacturer,
            &self.model_name,
            &self.model_description,
            &self.server,
            sink,
        )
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
    let auth_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |i| scheme_end + i);
    let authority = &base[..auth_end];
    if reference.starts_with('/') {
        return format!("{authority}{reference}");
    }
    let path = base[auth_end..].split(['?', '#']).next().unwrap_or("");
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let dir = if dir.is_empty() { "/" } else { dir };
    format!("{authority}{dir}{reference}")
}

/// Host part of an absolute `http(s)` URL (no port, user info or brackets), `None` for anything else.
pub fn url_host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then_some(host)
}

/// Parses a device description fetched from `location`.
pub fn parse(xml_text: &str, location: &str, server: &str) -> Result<RendererInfo> {
    let device = xml::first(xml_text, "device")
        .ok_or_else(|| DlnaError::Parse("no <device> in the description".into()))?;
    let get = |name: &str| xml::text(device, name).unwrap_or_default();
    let url_base = xml::text(xml_text, "URLBase").filter(|s| !s.is_empty());
    let base = url_base.as_deref().unwrap_or(location);
    let services: Vec<ServiceInfo> = xml::elements(device, "service")
        .into_iter()
        .filter_map(|s| {
            let service_type = xml::text(s, "serviceType")?;
            let control = xml::text(s, "controlURL").filter(|c| !c.is_empty())?;
            let control_url = resolve_url(base, &control);
            // The device must not send us to another machine (a service of the user's PC, another
            // host on the LAN): the commands only go to the host the description came from.
            let same_host = matches!(
                (url_host(&control_url), url_host(location)),
                (Some(a), Some(b)) if a.eq_ignore_ascii_case(b)
            );
            if !same_host {
                log::warn!("cast: ignoring {service_type} control URL {control_url}: other host than {location}");
                return None;
            }
            Some(ServiceInfo {
                service_type,
                control_url,
            })
        })
        .collect();
    let find = |kind: &str| {
        services
            .iter()
            .find(|s| s.service_type.contains(&format!(":service:{kind}:")))
            .cloned()
    };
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
        av_transport: find("AVTransport")
            .ok_or_else(|| DlnaError::Parse("the device has no AVTransport service".into()))?,
        rendering_control: find("RenderingControl"),
        connection_manager: find("ConnectionManager"),
    })
}

/// Downloads and parses the description at `location`.
pub fn fetch(location: &str, server: &str, timeout: Duration) -> Result<RendererInfo> {
    let resp = http_client::get(location, timeout)?;
    if resp.status != 200 {
        return Err(DlnaError::Http {
            status: resp.status,
        });
    }
    parse(&resp.text(), location, server)
}

#[cfg(test)]
mod tests;
