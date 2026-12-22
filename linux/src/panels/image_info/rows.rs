//! The rows of the picture information panel: core's rows in core's order, labelled here.

use lanterna_core::{InfoField, InfoRow, InfoValue};

use crate::i18n::{self, Key};
use crate::panels::settings::{Row, RowId};

fn label(field: InfoField) -> (RowId, Key) {
    match field {
        InfoField::FileName => (RowId::ImageInfoName, Key::ImageInfoName),
        InfoField::Format => (RowId::ImageInfoFormat, Key::ImageInfoFormat),
        InfoField::Size => (RowId::ImageInfoSize, Key::ImageInfoSize),
        InfoField::FileSize => (RowId::ImageInfoFileSize, Key::ImageInfoFileSize),
        InfoField::Frames => (RowId::ImageInfoFrames, Key::ImageInfoFrames),
        InfoField::Taken => (RowId::ImageInfoTaken, Key::ImageInfoTaken),
        InfoField::Camera => (RowId::ImageInfoCamera, Key::ImageInfoCamera),
        InfoField::Lens => (RowId::ImageInfoLens, Key::ImageInfoLens),
        InfoField::Exposure => (RowId::ImageInfoExposure, Key::ImageInfoExposure),
        InfoField::Focal => (RowId::ImageInfoFocal, Key::ImageInfoFocal),
        InfoField::Location => (RowId::ImageInfoLocation, Key::ImageInfoLocation),
        InfoField::Triangles => (RowId::ImageInfoTriangles, Key::InfoModelTriangles),
        InfoField::Vertices => (RowId::ImageInfoVertices, Key::InfoModelVertices),
        InfoField::Parts => (RowId::ImageInfoParts, Key::InfoModelParts),
        InfoField::Textures => (RowId::ImageInfoTextures, Key::InfoModelTextures),
        InfoField::MissingFiles => (RowId::ImageInfoMissingFiles, Key::InfoModelMissing),
    }
}

/// Read-only rows. A value too long for the panel (a file name, a lens) is cut with an ellipsis by
/// the row model, like a long statistics source; the accessibility tree carries the whole text as
/// the description of the row.
pub(super) fn image_info_rows(rows: &[InfoRow]) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let (id, key) = label(row.field);
            let value = match &row.value {
                InfoValue::Text(text) => text.clone(),
                InfoValue::Present => i18n::text(Key::ImageInfoLocationPresent).to_owned(),
            };
            Row::info(id, i18n::text(key), value)
        })
        .collect()
}
