use super::address_to_open;
use std::path::PathBuf;

#[test]
fn http_and_https_addresses_open_as_typed_without_the_spaces_around() {
    assert_eq!(
        address_to_open("  https://example.com/v.mp4?token=1 \n"),
        Some(PathBuf::from("https://example.com/v.mp4?token=1"))
    );
    assert_eq!(
        address_to_open("HTTP://user:secret@host:8080/a.m3u8"),
        Some(PathBuf::from("HTTP://user:secret@host:8080/a.m3u8"))
    );
}

#[test]
fn other_schemes_and_malformed_text_are_refused() {
    for text in [
        "",
        "   ",
        "file:///etc/passwd",
        "ftp://example.com/v.mp4",
        "rtsp://example.com/live",
        "example.com/v.mp4",
        "https://",
        "https://:80/x",
        "https://exa mple.com/x",
        "https://example.com/a\\b",
        "javascript:alert(1)",
    ] {
        assert_eq!(address_to_open(text), None, "{text:?}");
    }
}

#[test]
fn an_address_over_eight_kib_is_refused() {
    let long = format!("https://example.com/{}", "a".repeat(8 * 1024));
    assert_eq!(address_to_open(&long), None);
}
