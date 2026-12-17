//! Blocking calls to one MediaRenderer.

use std::collections::HashMap;
use std::time::Duration;

use super::description::{self, RendererInfo, ServiceInfo};
use super::time::{format_rel_time, parse_time};
use super::{DlnaError, Result, soap};

/// Transport state of the renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportState {
    Playing,
    /// `PAUSED_PLAYBACK`.
    Paused,
    Stopped,
    /// `TRANSITIONING`, also vendor variants such as `LG_TRANSITIONING`.
    Transitioning,
    NoMedia,
    Other(String),
}

impl TransportState {
    /// Maps the `CurrentTransportState` text.
    pub fn parse(s: &str) -> TransportState {
        let u = s.trim().to_ascii_uppercase();
        match u.as_str() {
            "PLAYING" => TransportState::Playing,
            "PAUSED_PLAYBACK" | "PAUSED" => TransportState::Paused,
            "STOPPED" => TransportState::Stopped,
            "NO_MEDIA_PRESENT" => TransportState::NoMedia,
            _ if u.contains("TRANSITION") => TransportState::Transitioning,
            _ => TransportState::Other(s.trim().to_string()),
        }
    }
}

/// Where the renderer is in the current item. `None` when the renderer does not say.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PositionInfo {
    pub track_time: Option<f64>,
    pub duration: Option<f64>,
}

/// A renderer with its service URLs. Cheap to share (`Send + Sync`); every call opens its own connection.
#[derive(Debug, Clone)]
pub struct Renderer {
    info: RendererInfo,
    /// Timeout of every call except `Play`.
    pub request_timeout: Duration,
    /// Timeout of `Play`: some TVs answer only once playback has started (up to ~8 s on the LG).
    pub play_timeout: Duration,
}

impl Renderer {
    pub fn new(info: RendererInfo) -> Renderer {
        Renderer { info, request_timeout: Duration::from_secs(8), play_timeout: Duration::from_secs(15) }
    }

    /// Fetches the description at `location` and builds the renderer.
    pub fn connect(location: &str, server: &str, timeout: Duration) -> Result<Renderer> {
        Ok(Renderer::new(description::fetch(location, server, timeout)?))
    }

    pub fn info(&self) -> &RendererInfo {
        &self.info
    }

    fn av(&self, action: &str, args: &[(&str, &str)], timeout: Duration) -> Result<HashMap<String, String>> {
        let mut all = vec![("InstanceID", "0")];
        all.extend_from_slice(args);
        let s = &self.info.av_transport;
        soap::call(&s.control_url, &s.service_type, action, &all, timeout)
    }

    fn rc(&self, action: &str, args: &[(&str, &str)]) -> Result<HashMap<String, String>> {
        let s = service(&self.info.rendering_control, "RenderingControl")?;
        let mut all = vec![("InstanceID", "0"), ("Channel", "Master")];
        all.extend_from_slice(args);
        soap::call(&s.control_url, &s.service_type, action, &all, self.request_timeout)
    }

    /// The `Sink` list of `GetProtocolInfo` (what the renderer can play).
    pub fn protocol_info(&self) -> Result<String> {
        let s = service(&self.info.connection_manager, "ConnectionManager")?;
        let mut out = soap::call(&s.control_url, &s.service_type, "GetProtocolInfo", &[], self.request_timeout)?;
        out.remove("Sink").ok_or_else(|| DlnaError::Parse("GetProtocolInfo without Sink".into()))
    }

    /// `SetAVTransportURI`; `didl` is the raw DIDL-Lite document (see [`super::didl::build`]).
    pub fn set_uri(&self, url: &str, didl: &str) -> Result<()> {
        self.av("SetAVTransportURI", &[("CurrentURI", url), ("CurrentURIMetaData", didl)], self.request_timeout).map(drop)
    }

    pub fn play(&self) -> Result<()> {
        self.av("Play", &[("Speed", "1")], self.play_timeout).map(drop)
    }

    pub fn pause(&self) -> Result<()> {
        self.av("Pause", &[], self.request_timeout).map(drop)
    }

    pub fn stop(&self) -> Result<()> {
        self.av("Stop", &[], self.request_timeout).map(drop)
    }

    /// `Seek` with `REL_TIME`.
    pub fn seek(&self, secs: f64) -> Result<()> {
        let target = format_rel_time(secs);
        self.av("Seek", &[("Unit", "REL_TIME"), ("Target", &target)], self.request_timeout).map(drop)
    }

    pub fn position(&self) -> Result<PositionInfo> {
        let out = self.av("GetPositionInfo", &[], self.request_timeout)?;
        let t = |k: &str| out.get(k).and_then(|v| parse_time(v));
        Ok(PositionInfo { track_time: t("RelTime"), duration: t("TrackDuration") })
    }

    pub fn transport(&self) -> Result<TransportState> {
        let out = self.av("GetTransportInfo", &[], self.request_timeout)?;
        out.get("CurrentTransportState")
            .map(|s| TransportState::parse(s))
            .ok_or_else(|| DlnaError::Parse("GetTransportInfo without CurrentTransportState".into()))
    }

    /// Master volume, 0 to 100.
    pub fn volume(&self) -> Result<u8> {
        let out = self.rc("GetVolume", &[])?;
        out.get("CurrentVolume")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.min(100) as u8)
            .ok_or_else(|| DlnaError::Parse("GetVolume without CurrentVolume".into()))
    }

    pub fn set_volume(&self, volume: u8) -> Result<()> {
        let v = volume.min(100).to_string();
        self.rc("SetVolume", &[("DesiredVolume", &v)]).map(drop)
    }

    pub fn mute(&self) -> Result<bool> {
        let out = self.rc("GetMute", &[])?;
        out.get("CurrentMute")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .ok_or_else(|| DlnaError::Parse("GetMute without CurrentMute".into()))
    }

    pub fn set_mute(&self, mute: bool) -> Result<()> {
        self.rc("SetMute", &[("DesiredMute", if mute { "1" } else { "0" })]).map(drop)
    }
}

fn service<'a>(s: &'a Option<ServiceInfo>, name: &str) -> Result<&'a ServiceInfo> {
    s.as_ref().ok_or_else(|| DlnaError::Unsupported(format!("no {name} service")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_state_mapping() {
        assert_eq!(TransportState::parse("PLAYING"), TransportState::Playing);
        assert_eq!(TransportState::parse(" playing "), TransportState::Playing);
        assert_eq!(TransportState::parse("PAUSED_PLAYBACK"), TransportState::Paused);
        assert_eq!(TransportState::parse("STOPPED"), TransportState::Stopped);
        assert_eq!(TransportState::parse("TRANSITIONING"), TransportState::Transitioning);
        assert_eq!(TransportState::parse("LG_TRANSITIONING"), TransportState::Transitioning);
        assert_eq!(TransportState::parse("NO_MEDIA_PRESENT"), TransportState::NoMedia);
        assert_eq!(TransportState::parse("RECORDING"), TransportState::Other("RECORDING".into()));
    }
}
