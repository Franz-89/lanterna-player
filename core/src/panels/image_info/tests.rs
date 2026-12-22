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
