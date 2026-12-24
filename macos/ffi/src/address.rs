//! Network addresses for the Swift app. The rules (what is accepted, the name shown, what a log may
//! contain) are the core's `media::address`; this file only hands them over.

use lanterna_core as lc;
use lanterna_core::media::address;

use crate::mirror::mirror_enum;

/// The address in `input` when it is a direct HTTP or HTTPS one (surrounding white space removed, the
/// rest kept as typed), `None` for anything else.
#[uniffi::export]
pub fn parse_address(input: String) -> Option<String> {
    address::parse(&input).ok().map(str::to_owned)
}

/// Whether a source path stored by the app is a network address (and not a local file).
#[uniffi::export]
pub fn is_address(path: String) -> bool {
    address::from_path(std::path::Path::new(&path)).is_some()
}

/// The name to show for a source: the file name of a path, or the last part of an address without its
/// user name, password, query and fragment.
#[uniffi::export]
pub fn source_display_name(path: String) -> String {
    address::display_name(std::path::Path::new(&path))
}

/// The text of a source that may be logged or copied: an address without its user name, password, query
/// and fragment, any other path as it is.
#[uniffi::export]
pub fn source_log_label(path: String) -> String {
    address::log_label(&path)
}

/// What a row of the image information panel is about; the order of the rows is the order here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum InfoField {
    FileName,
    Format,
    Size,
    FileSize,
    Frames,
    Taken,
    Camera,
    Lens,
    Exposure,
    Focal,
    Location,
    Triangles,
    Vertices,
    Points,
    Parts,
    Textures,
    MissingFiles,
}

mirror_enum!(
    lc::InfoField,
    InfoField;
    FileName,
    Format,
    Size,
    FileSize,
    Frames,
    Taken,
    Camera,
    Lens,
    Exposure,
    Focal,
    Location,
    Triangles,
    Vertices,
    Points,
    Parts,
    Textures,
    MissingFiles,
);

/// The value of an information row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum InfoValue {
    /// Text with no word to translate (names, numbers, units).
    Text { text: String },
    /// A yes the app writes in its own words (the picture has a location).
    Present,
}

impl From<lc::InfoValue> for InfoValue {
    fn from(value: lc::InfoValue) -> Self {
        match value {
            lc::InfoValue::Text(text) => InfoValue::Text { text },
            lc::InfoValue::Present => InfoValue::Present,
        }
    }
}

impl From<InfoValue> for lc::InfoValue {
    fn from(value: InfoValue) -> Self {
        match value {
            InfoValue::Text { text } => lc::InfoValue::Text(text),
            InfoValue::Present => lc::InfoValue::Present,
        }
    }
}

/// One row of the image information panel.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InfoRow {
    pub field: InfoField,
    pub value: InfoValue,
}

impl From<lc::InfoRow> for InfoRow {
    fn from(row: lc::InfoRow) -> Self {
        InfoRow {
            field: row.field.into(),
            value: row.value.into(),
        }
    }
}

impl From<InfoRow> for lc::InfoRow {
    fn from(row: InfoRow) -> Self {
        lc::InfoRow {
            field: row.field.into(),
            value: row.value.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_are_addresses() {
        assert_eq!(
            parse_address("  https://example.test/a.mp4\n".into()).as_deref(),
            Some("https://example.test/a.mp4")
        );
        for input in ["ftp://x/y", "file:///a.mp4", "/tmp/a.mp4", "", "http://"] {
            assert_eq!(parse_address(input.into()), None, "{input}");
        }
    }

    #[test]
    fn info_rows_keep_their_field_and_value() {
        let text = lc::InfoRow {
            field: lc::InfoField::Camera,
            value: lc::InfoValue::Text("SONY ILCE-7M3".into()),
        };
        assert_eq!(
            InfoRow::from(text),
            InfoRow {
                field: InfoField::Camera,
                value: InfoValue::Text {
                    text: "SONY ILCE-7M3".into()
                },
            }
        );
        let place = lc::InfoRow {
            field: lc::InfoField::Location,
            value: lc::InfoValue::Present,
        };
        assert_eq!(
            InfoRow::from(place),
            InfoRow {
                field: InfoField::Location,
                value: InfoValue::Present,
            }
        );
    }

    #[test]
    fn shown_and_logged_text_has_no_credentials_or_query() {
        let url = "https://user:secret@example.test/dir/clip.mp4?token=abc#frag";
        assert!(is_address(url.into()));
        assert_eq!(source_display_name(url.into()), "clip.mp4");
        let label = source_log_label(url.into());
        for hidden in ["user", "secret", "token", "frag"] {
            assert!(!label.contains(hidden), "{label}");
        }
        assert!(!is_address("/Users/me/clip.mp4".into()));
        assert_eq!(source_display_name("/Users/me/clip.mp4".into()), "clip.mp4");
    }
}
