//! The rows of the picture information panel: core's rows in core's order, labelled here.

use lanterna_core::image::{InfoField, InfoRow, InfoValue};

use crate::panels::settings::settings_panel::{Row, RowId};
use crate::strings::{self, Key};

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
        InfoField::MissingFiles => (RowId::ImageInfoMissing, Key::InfoModelMissing),
    }
}

/// Read-only rows. A long value (file name, lens) wraps inside its row, so it stays whole for the
/// eye and for assistive technology.
pub(super) fn image_info_rows(rows: &[InfoRow]) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let (id, key) = label(row.field);
            let value = match &row.value {
                InfoValue::Text(text) => text.clone(),
                InfoValue::Present => strings::text(Key::ImageInfoLocationPresent).to_owned(),
            };
            Row::info(id, strings::text(key), value)
        })
        .collect()
}
