use super::*;
use crate::panels::settings::settings_panel::{Control, RowId};
use crate::strings;
use lanterna_core::image::{InfoField, InfoValue};
use lanterna_core::{ImageDetails, ImageFormat, MediaKind};

fn row(field: InfoField, value: InfoValue) -> InfoRow {
    InfoRow { field, value }
}

fn text(field: InfoField, value: &str) -> InfoRow {
    row(field, InfoValue::Text(value.into()))
}

fn value_of(row: &crate::panels::settings::settings_panel::Row) -> &str {
    match &row.control {
        Control::Info { value } => value,
        other => panic!("not a read-only row: {other:?}"),
    }
}

#[test]
fn rows_follow_cores_order_with_their_labels_and_values() {
    strings::set_language(strings::Lang::En);
    let core = [
        text(InfoField::FileName, "IMG_0042.jpg"),
        text(InfoField::Format, "JPEG"),
        text(InfoField::Size, "6000 \u{00d7} 4000"),
        text(InfoField::FileSize, "8.2 MB"),
        text(InfoField::Frames, "12"),
        text(InfoField::Taken, "2026-12-01 10:20"),
        text(InfoField::Camera, "Maker Model"),
        text(InfoField::Lens, "35 mm f/1.8"),
        text(InfoField::Exposure, "1/250 s, f/2.8, ISO 100"),
        text(InfoField::Focal, "35 mm"),
        row(InfoField::Location, InfoValue::Present),
    ];
    let rows = rows::image_info_rows(&core);
    let ids: Vec<RowId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            RowId::ImageInfoName,
            RowId::ImageInfoFormat,
            RowId::ImageInfoSize,
            RowId::ImageInfoFileSize,
            RowId::ImageInfoFrames,
            RowId::ImageInfoTaken,
            RowId::ImageInfoCamera,
            RowId::ImageInfoLens,
            RowId::ImageInfoExposure,
            RowId::ImageInfoFocal,
            RowId::ImageInfoLocation,
        ]
    );
    let labels: Vec<&str> = rows.iter().map(|r| r.label).collect();
    assert_eq!(
        labels,
        [
            "Name",
            "Format",
            "Dimensions",
            "File size",
            "Frames",
            "Date taken",
            "Camera",
            "Lens",
            "Exposure",
            "Focal length",
            "Location",
        ]
    );
    assert_eq!(value_of(&rows[0]), "IMG_0042.jpg");
    // A location is a yes in the language of the app, never a coordinate.
    assert_eq!(value_of(&rows[10]), "Saved in the photo");
}

#[test]
fn the_rows_of_a_model_are_labelled() {
    strings::set_language(strings::Lang::En);
    let rows = rows::image_info_rows(&[
        text(InfoField::Triangles, "12345"),
        text(InfoField::Vertices, "6789"),
        text(InfoField::Parts, "3"),
        text(InfoField::Textures, "2"),
        text(InfoField::MissingFiles, "a.mtl"),
    ]);
    let ids: Vec<RowId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            RowId::ImageInfoTriangles,
            RowId::ImageInfoVertices,
            RowId::ImageInfoParts,
            RowId::ImageInfoTextures,
            RowId::ImageInfoMissing,
        ]
    );
    let labels: Vec<&str> = rows.iter().map(|r| r.label).collect();
    assert_eq!(
        labels,
        [
            "Triangles",
            "Vertices",
            "Parts",
            "Textures",
            "Missing files"
        ]
    );
}

#[test]
fn the_panel_is_offered_for_a_model_and_a_picture_not_for_a_video() {
    use lanterna_core::MediaProfile;
    let of = |kind| offered(true, MediaProfile::for_kind(kind));
    assert!(of(MediaKind::Model) && of(MediaKind::Image));
    assert!(!of(MediaKind::Video) && !of(MediaKind::Audio));
}

#[test]
fn fields_core_does_not_know_have_no_row_and_the_panel_is_read_only() {
    strings::set_language(strings::Lang::En);
    let rows = rows::image_info_rows(&[
        text(InfoField::Format, "PNG"),
        text(InfoField::Size, "64 \u{00d7} 64"),
    ]);
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| matches!(r.control, Control::Info { .. }))
    );
    assert!(rows::image_info_rows(&[]).is_empty());
}

#[test]
fn a_long_value_stays_whole_in_its_row() {
    strings::set_language(strings::Lang::En);
    let name = format!("{}.jpg", "a-very-long-file-name-".repeat(8));
    let rows = rows::image_info_rows(&[text(InfoField::FileName, &name)]);
    assert_eq!(value_of(&rows[0]), name);
    assert_eq!(rows[0].selected_label(), name);
}

#[test]
fn the_panel_is_offered_for_every_picture_and_for_nothing_else() {
    assert!(offered(true, MediaProfile::for_kind(MediaKind::Image)));
    let animation = MediaProfile::for_parts(
        MediaKind::Image,
        15.0,
        Some(&ImageDetails {
            format: Some(ImageFormat::Gif),
            animated: true,
            frame_count: Some(150),
            loop_count: Some(0),
            converted: false,
            motion: false,
            hdr: false,
        }),
    );
    assert!(offered(true, animation));
    for kind in [MediaKind::Video, MediaKind::Audio] {
        assert!(
            !offered(true, MediaProfile::for_kind(kind)),
            "{kind:?} is not a picture"
        );
    }
    assert!(!offered(false, MediaProfile::for_kind(MediaKind::Image)));
    assert!(!offered(false, MediaProfile::default()));
}

#[test]
fn a_read_of_a_replaced_load_or_of_a_closed_panel_is_dropped() {
    let open = Arc::new(AtomicBool::new(true));
    let other = Arc::new(AtomicBool::new(true));
    assert!(is_current(Some(&open), &open, Some("a.jpg"), "a.jpg"));
    // The next picture is on screen already.
    assert!(!is_current(Some(&open), &open, Some("b.jpg"), "a.jpg"));
    // The panel was closed, or closed and opened again, since the read started.
    assert!(!is_current(None, &open, Some("a.jpg"), "a.jpg"));
    assert!(!is_current(Some(&other), &open, Some("a.jpg"), "a.jpg"));
    // Nothing is open any more.
    assert!(!is_current(Some(&open), &open, None, "a.jpg"));
}
