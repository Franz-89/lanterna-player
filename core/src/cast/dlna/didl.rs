//! DIDL-Lite metadata for `SetAVTransportURI`.

use super::time::format_duration;
use super::xml::escape;

/// `upnp:class` of the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DidlClass {
    Video,
    Audio,
}

impl DidlClass {
    fn upnp_class(self) -> &'static str {
        match self {
            DidlClass::Video => "object.item.videoItem",
            DidlClass::Audio => "object.item.audioItem.musicTrack",
        }
    }
}

/// One playable item. Fields are raw text: [`build`] escapes them.
#[derive(Debug, Clone, PartialEq)]
pub struct DidlItem {
    pub title: String,
    pub class: DidlClass,
    pub url: String,
    pub mime: String,
    /// Fourth field of `protocolInfo`, e.g. `DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=...` (`*` when unknown).
    pub features: String,
    pub duration_secs: Option<f64>,
    pub size: Option<u64>,
    pub album_art_url: Option<String>,
    /// External SRT subtitle URL.
    pub subtitle_url: Option<String>,
}

impl DidlItem {
    /// A video item with no optional parts.
    pub fn video(title: &str, url: &str, mime: &str, features: &str) -> DidlItem {
        DidlItem {
            title: title.into(),
            class: DidlClass::Video,
            url: url.into(),
            mime: mime.into(),
            features: features.into(),
            duration_secs: None,
            size: None,
            album_art_url: None,
            subtitle_url: None,
        }
    }

    /// An audio item with no optional parts.
    pub fn audio(title: &str, url: &str, mime: &str, features: &str) -> DidlItem {
        DidlItem {
            class: DidlClass::Audio,
            ..DidlItem::video(title, url, mime, features)
        }
    }
}

/// The DIDL-Lite document. Pass it as the `CurrentURIMetaData` argument of
/// [`Renderer::set_uri`](super::Renderer::set_uri) without escaping it (the SOAP layer does that).
pub fn build(item: &DidlItem) -> String {
    let mut res = format!(
        "<res protocolInfo=\"http-get:*:{}:{}\"",
        escape(&item.mime),
        escape(&item.features)
    );
    if let Some(d) = item.duration_secs {
        res.push_str(&format!(" duration=\"{}\"", format_duration(d)));
    }
    if let Some(s) = item.size {
        res.push_str(&format!(" size=\"{s}\""));
    }
    res.push_str(&format!(">{}</res>", escape(&item.url)));
    let mut extra = String::new();
    if let Some(art) = &item.album_art_url {
        extra.push_str(&format!(
            "<upnp:albumArtURI>{}</upnp:albumArtURI>",
            escape(art)
        ));
    }
    let mut caption = String::new();
    if let Some(sub) = &item.subtitle_url {
        // Both forms, as the LG accepted them: an extra `res` and the Samsung-style caption element.
        res.push_str(&format!(
            "<res protocolInfo=\"http-get:*:text/srt:*\">{}</res>",
            escape(sub)
        ));
        caption = format!(
            "<sec:CaptionInfoEx sec:type=\"srt\">{}</sec:CaptionInfoEx>",
            escape(sub)
        );
    }
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" xmlns:sec=\"http://www.sec.co.kr/\" \
         xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\">\
         <item id=\"1\" parentID=\"0\" restricted=\"1\"><dc:title>{}</dc:title><upnp:class>{}</upnp:class>{extra}{res}{caption}</item></DIDL-Lite>",
        escape(&item.title),
        item.class.upnp_class()
    )
}

#[cfg(test)]
mod tests;
