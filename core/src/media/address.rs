//! Direct network media addresses and their stable library identity.

use std::{borrow::Cow, path::Path};

use crate::common::util::file_key;
use crate::engine::mpv::Mpv;
use crate::error::{CoreError, Result};
use crate::video360::insta360::open::mpv_quote;

const MAX_ADDRESS_BYTES: usize = 8 * 1024;
pub(crate) const NETWORK_TIMEOUT_SECONDS: &str = "15";

/// Validates a direct HTTP(S) address, retaining its spelling for resume and recents.
pub fn parse(input: &str) -> Result<&str> {
    let address = input.trim();
    let supported = address.len() <= MAX_ADDRESS_BYTES
        && http_parts(address).is_some_and(|(_, rest)| {
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let host = host.rsplit('@').next().unwrap_or_default();
            !host.is_empty()
                && !host.starts_with(':')
                && !address.contains('\\')
                && !address.chars().any(|c| c.is_whitespace() || c.is_control())
        });
    if supported {
        Ok(address)
    } else {
        Err(CoreError::OpenRefused(
            "enter a valid HTTP or HTTPS address".into(),
        ))
    }
}

/// Identifies addresses already stored as source paths by the library.
pub fn from_path(path: &Path) -> Option<&str> {
    let value = path.to_str()?;
    parse(value).ok().filter(|address| *address == value)
}

pub(crate) fn seekable(mpv: &Mpv, duration: f64) -> bool {
    duration.is_finite()
        && duration > 0.0
        && mpv.get_property_bool("seekable").unwrap_or(false)
        && !mpv.get_property_bool("partially-seekable").unwrap_or(true)
}

pub(crate) fn preview_allowed(mpv: &Mpv, duration: f64) -> bool {
    // Adaptive manifests can expose a finite seek window during a live presentation.
    seekable(mpv, duration)
        && mpv.get_property_string("file-format").is_ok_and(|format| {
            !format
                .split(',')
                .any(|name| matches!(name, "hls" | "dash" | "applehttp"))
        })
}

pub(crate) fn source_key(path: &Path) -> Result<String> {
    from_path(path).map_or_else(|| file_key(path), |address| Ok(address.to_owned()))
}

pub(crate) fn mpv_address(address: &str) -> Cow<'_, str> {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.into();
    };
    if scheme.bytes().any(|c| c.is_ascii_uppercase()) {
        format!("{}://{rest}", scheme.to_ascii_lowercase()).into()
    } else {
        address.into()
    }
}

pub(crate) fn load_options() -> String {
    // The stream option covers the initial request and its redirects. The demuxer option
    // constrains FFmpeg's later opens, including HLS segments and keys and DASH fragments.
    let whitelist = mpv_quote("http,https,tcp,tls,crypto");
    let lavf = mpv_quote(&format!("protocol_whitelist={whitelist}"));
    format!(
        "stream-lavf-o={lavf},demuxer-lavf-o={lavf},demuxer-lavf-propagate-opts=yes,\
         load-unsafe-playlists=no,playlist-inherit-options=yes"
    )
}

fn http_parts(address: &str) -> Option<(&str, &str)> {
    address.split_once("://").filter(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

/// Source label for diagnostics. Excludes user info, query and fragment from HTTP(S) addresses.
pub(crate) fn log_label(source: &str) -> String {
    let Some((scheme, rest)) = http_parts(source) else {
        return source.to_owned();
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}/{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_keep_path_and_query_case() {
        let input = "HTTPS://example.test/Live.m3u8?Key=Value";
        assert_eq!(parse(&format!("  {input}\r\n")).unwrap(), input);
        assert_eq!(source_key(Path::new(input)).unwrap(), input);
        assert_eq!(
            mpv_address(input),
            "https://example.test/Live.m3u8?Key=Value"
        );
        assert!(parse("http://[::1]:8000/live.mpd").is_ok());
    }

    #[test]
    fn only_http_and_https_addresses_are_accepted() {
        for input in [
            "ftp://example.test/file",
            "file:///test.mp4",
            "rtsp://example.test/live",
            "https:///file",
            "https://:80/file",
            "https://test/with spaces",
            "https://test\\file",
            "https://test/one\nhttps://test/two",
            "C:\\test.mp4",
        ] {
            assert!(parse(input).unwrap_err().is_open_refused(), "{input}");
        }
    }

    #[test]
    fn address_length_is_capped_in_bytes_after_trimming() {
        let prefix = "https://example.test/";
        let address = format!("{prefix}{}", "a".repeat(MAX_ADDRESS_BYTES - prefix.len()));
        assert!(parse(&format!("  {address}\r\n")).is_ok());
        assert!(parse(&format!("{address}a")).unwrap_err().is_open_refused());
        let multibyte = format!("{prefix}{}", "é".repeat(MAX_ADDRESS_BYTES / 2));
        assert!(parse(&multibyte).unwrap_err().is_open_refused());
    }

    #[test]
    fn address_log_excludes_credentials_and_tokens() {
        assert_eq!(
            log_label("https://user:pass@example.test/media.mp4?token=123#fragment"),
            "https://example.test/media.mp4"
        );
        let address = format!(
            "https://user:pass@example.test/media.mp4?token={}#fragment",
            "a".repeat(MAX_ADDRESS_BYTES)
        );
        assert_eq!(log_label(&address), "https://example.test/media.mp4");
        assert_eq!(log_label("media #1.mp4"), "media #1.mp4");
    }
}
