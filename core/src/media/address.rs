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
pub fn log_label(source: &str) -> String {
    let Some((scheme, rest)) = http_parts(source) else {
        return source.to_owned();
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}/{path}")
}

/// `text` with every HTTP(S) address in it reduced to [`log_label`]: for lines an outside library
/// writes (mpv warnings can quote the full address it was given, credentials and query included).
pub fn redact_text(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = ["http://", "https://"]
        .iter()
        .filter_map(|p| lower[at..].find(p).map(|i| at + i))
        .min()
    {
        out.push_str(&text[at..found]);
        let end = text[found..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
            .map_or(text.len(), |i| found + i);
        out.push_str(&log_label(&text[found..end]));
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// Name shown for a source: the last path segment of an HTTP(S) address (host when the path is
/// empty), or the file name of a local path. Never includes user info, query or fragment.
pub fn display_name(path: &Path) -> String {
    let Some(address) = from_path(path) else {
        return path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
    };
    let (_, rest) = http_parts(address).unwrap_or_default();
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let name = path.rsplit('/').next().unwrap_or_default();
    if name.is_empty() {
        authority.rsplit('@').next().unwrap_or_default().to_owned()
    } else {
        name.to_owned()
    }
}

/// Keeps mpv's `media-title` unless it merely repeats the address (mpv derives it from the URL,
/// which can carry a query or user info).
pub fn stream_title<'a>(path: &Path, title: &'a str) -> Option<&'a str> {
    let Some(address) = from_path(path) else {
        return Some(title).filter(|t| !t.is_empty());
    };
    let (_, rest) = http_parts(address).unwrap_or_default();
    let tail = rest.rsplit('/').next().unwrap_or_default();
    let from_url = title.is_empty()
        || title == address
        || title == rest
        || title == tail
        || (title.contains(['?', '#', '@']) && address.contains(title))
        || title == display_name(path);
    (!from_url).then_some(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_log_lines_lose_credentials_query_and_fragment_of_every_address() {
        let line = "Opening https://user:secret@h.test/a/b.m3u8?token=abc#x, then (HTTP://k.test/c?d=1) failed: \"http://u:p@z.test:81/q?k=v\"";
        let out = redact_text(line);
        assert_eq!(
            out,
            "Opening https://h.test/a/b.m3u8 then (HTTP://k.test/c) failed: \"http://z.test:81/q\""
        );
        for secret in ["secret", "token", "abc", "u:p", "d=1", "k=v"] {
            assert!(!out.contains(secret), "{secret} in {out}");
        }
        // Text without an address is untouched.
        assert_eq!(
            redact_text("no address, 100% sure"),
            "no address, 100% sure"
        );
    }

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

    #[test]
    fn display_name_is_the_last_segment_without_secrets() {
        let name = |s: &str| display_name(Path::new(s));
        assert_eq!(
            name("http://user:pass@127.0.0.1:8765/h264-1080p.mp4?token=abc#x"),
            "h264-1080p.mp4"
        );
        assert_eq!(name("https://example.test/a/b/"), "example.test");
        assert_eq!(
            name("https://u:p@example.test:81?token=1"),
            "example.test:81"
        );
        assert_eq!(
            display_name(&Path::new("media").join("clip.mkv")),
            "clip.mkv"
        );
    }

    #[test]
    fn stream_title_drops_titles_taken_from_the_address() {
        let path = Path::new("http://u:p@example.test/v.mp4?token=abc");
        assert_eq!(stream_title(path, "v.mp4?token=abc"), None);
        assert_eq!(stream_title(path, "v.mp4"), None);
        assert_eq!(stream_title(path, "u:p@example.test/v.mp4?token=abc"), None);
        assert_eq!(stream_title(path, "Radio Name"), Some("Radio Name"));
        assert_eq!(stream_title(Path::new("a.mkv"), "Movie"), Some("Movie"));
        assert_eq!(stream_title(Path::new("a.mkv"), ""), None);
    }
}
