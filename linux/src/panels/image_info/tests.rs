use super::*;
use crate::i18n::{self, Key};
use crate::panels::settings::{Control, Row, RowId};
use lanterna_core::{InfoField, InfoValue, MediaKind};
use std::time::Duration;

fn row(field: InfoField, value: InfoValue) -> InfoRow {
    InfoRow { field, value }
}

fn text(field: InfoField, value: &str) -> InfoRow {
    row(field, InfoValue::Text(value.into()))
}

fn value_of(row: &Row) -> &str {
    match &row.control {
        Control::Info { value } => value,
        other => panic!("not a read-only row: {other:?}"),
    }
}

#[test]
fn rows_follow_cores_order_with_their_labels_and_values() {
    i18n::set_language(i18n::Lang::En);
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
fn the_model_rows_are_labelled_in_core_order() {
    i18n::set_language(i18n::Lang::En);
    let core = [
        text(InfoField::FileName, "chair.glb"),
        text(InfoField::Format, "glTF binary"),
        text(InfoField::Triangles, "1,200"),
        text(InfoField::Vertices, "700"),
        text(InfoField::Parts, "3"),
        text(InfoField::Textures, "2"),
        text(InfoField::FileSize, "1.2 MB"),
        text(InfoField::MissingFiles, "a.png"),
    ];
    let rows = rows::image_info_rows(&core);
    let ids: Vec<RowId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            RowId::ImageInfoName,
            RowId::ImageInfoFormat,
            RowId::ImageInfoTriangles,
            RowId::ImageInfoVertices,
            RowId::ImageInfoParts,
            RowId::ImageInfoTextures,
            RowId::ImageInfoFileSize,
            RowId::ImageInfoMissingFiles,
        ]
    );
    let labels: Vec<&str> = rows.iter().map(|r| r.label).collect();
    assert_eq!(
        labels,
        [
            "Name",
            "Format",
            "Triangles",
            "Vertices",
            "Parts",
            "Textures",
            "File size",
            "Missing files",
        ]
    );
    assert!(
        rows.iter()
            .all(|r| matches!(r.control, Control::Info { .. }))
    );
}

#[test]
fn only_the_rows_core_sends_are_shown_and_all_of_them_only_inform() {
    i18n::set_language(i18n::Lang::En);
    let rows = rows::image_info_rows(&[
        text(InfoField::FileName, "a.png"),
        text(InfoField::Size, "10 \u{00d7} 20"),
    ]);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(Row::is_info));
    assert!(rows::image_info_rows(&[]).is_empty());
}

#[test]
fn the_panel_is_offered_for_a_picture_or_a_model_and_not_for_a_video_or_nothing() {
    assert!(offered(true, MediaProfile::for_kind(MediaKind::Image)));
    assert!(offered(true, MediaProfile::for_kind(MediaKind::Model)));
    for kind in [MediaKind::Video, MediaKind::Audio] {
        assert!(!offered(true, MediaProfile::for_kind(kind)), "{kind:?}");
    }
    // Nothing is open: the profile of the last file means nothing.
    assert!(!offered(false, MediaProfile::for_kind(MediaKind::Image)));
}

#[test]
fn rows_belong_to_the_load_they_were_read_for_and_a_late_read_is_dropped() {
    let first = Instant::now();
    let second = first + Duration::from_millis(5);
    // The same picture, still the open load.
    assert!(read_is_current(Some(first), Some(first)));
    // Read for the previous picture, finished after the next one loaded.
    assert!(!read_is_current(Some(first), Some(second)));
    // Read while nothing was loaded, or nothing is open now.
    assert!(!read_is_current(None, None));
    assert!(!read_is_current(Some(first), None));
}

#[test]
fn the_panel_is_read_only_has_no_footnote_and_keeps_its_rows_when_new_ones_arrive() {
    i18n::set_language(i18n::Lang::En);
    let mut panel = SettingsPanel::image_info(Vec::new(), 600.0);
    assert_eq!(panel.kind, PanelKind::ImageInfo);
    assert_eq!(panel.kind.title(), i18n::text(Key::ImageInfo));
    assert!(!panel.kind.has_footnote());
    assert_eq!(panel.footnote_h, 0.0);
    // No row can take the focus: the keyboard rests on the close button.
    assert_eq!(panel.focus, crate::panels::settings::Stop::Close);
    panel.set_rows(rows::image_info_rows(&[text(InfoField::FileName, "a.jpg")]));
    assert_eq!(panel.rows.len(), 1);
    // The next picture's rows replace these ones in one step; nothing sits in between.
    panel.set_rows(rows::image_info_rows(&[
        text(InfoField::FileName, "b.jpg"),
        text(InfoField::Format, "JPEG"),
    ]));
    assert_eq!(value_of(&panel.rows[0]), "b.jpg");
    assert_eq!(panel.rows.len(), 2);
    assert_eq!(panel.focus, crate::panels::settings::Stop::Close);
}

#[test]
fn a_long_value_is_whole_in_the_accessibility_description_of_its_row() {
    use crate::a11y::{Key as A11yKey, describe};
    use crate::controls::layer::Model;
    i18n::set_language(i18n::Lang::En);
    let name = format!("{}.jpg", "a_very_long_file_name_".repeat(8));
    let mut m = Model {
        wanted: true,
        empty: false,
        ..Model::default()
    };
    m.panel = Some(Panel::Settings(SettingsPanel::image_info(
        rows::image_info_rows(&[text(InfoField::FileName, &name)]),
        600.0,
    )));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let panel = specs.iter().find(|s| s.key == A11yKey::Settings).unwrap();
    assert_eq!(panel.name, i18n::text(Key::ImageInfo));
    let row = specs.iter().find(|s| s.key == A11yKey::Row(0)).unwrap();
    assert_eq!(row.name, i18n::text(Key::ImageInfoName));
    assert_eq!(row.description.as_deref(), Some(name.as_str()));
    assert!(!row.focusable);
}
