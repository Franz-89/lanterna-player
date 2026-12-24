use super::*;
use crate::panels::settings::Control;
use crate::panels::tests::t;

#[test]
fn each_fact_becomes_a_read_only_row_in_the_same_order() {
    let facts = [
        (InfoField::FileName, InfoValue::Text("a.jpg".into())),
        (InfoField::Lens, InfoValue::Text("50 mm".into())),
        (InfoField::Location, InfoValue::Present),
    ]
    .map(|(field, value)| InfoRow { field, value });
    let rows = image_info_rows(&facts, &t);
    let shown: Vec<_> = rows
        .iter()
        .map(|r| (r.id, r.label, r.selected_label(&t)))
        .collect();
    assert_eq!(
        shown,
        [
            (RowId::ImageInfoName, t("image_info_name"), "a.jpg".into()),
            (RowId::ImageInfoLens, t("image_info_lens"), "50 mm".into()),
            (
                RowId::ImageInfoLocation,
                t("image_info_location"),
                t("image_info_location_present").to_owned()
            ),
        ]
    );
    assert!(
        rows.iter()
            .all(|r| matches!(r.control, Control::Info { .. }))
    );
}

#[test]
fn the_model_rows_are_labelled_in_core_order() {
    let text = |field, value: &str| InfoRow {
        field,
        value: InfoValue::Text(value.into()),
    };
    let facts = [
        text(InfoField::FileName, "chair.glb"),
        text(InfoField::Format, "glTF binary"),
        text(InfoField::Triangles, "1,200"),
        text(InfoField::Vertices, "700"),
        text(InfoField::Points, "5,000"),
        text(InfoField::Parts, "3"),
        text(InfoField::Textures, "2"),
        text(InfoField::FileSize, "1.2 MB"),
        text(InfoField::MissingFiles, "a.png"),
    ];
    let rows = image_info_rows(&facts, &t);
    let ids: Vec<RowId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            RowId::ImageInfoName,
            RowId::ImageInfoFormat,
            RowId::ImageInfoTriangles,
            RowId::ImageInfoVertices,
            RowId::ImageInfoPoints,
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
            t("image_info_name"),
            t("image_info_format"),
            t("info_model_triangles"),
            t("info_model_vertices"),
            t("info_model_points"),
            t("info_model_parts"),
            t("info_model_textures"),
            t("image_info_file_size"),
            t("info_model_missing"),
        ]
    );
    assert!(
        rows.iter()
            .all(|r| matches!(r.control, Control::Info { .. }))
    );
}
