//! The rows of the information panel of a picture: one for each fact read from the file, in the order of the facts.

use super::settings::{Row, RowId};
use crate::image::{InfoField, InfoRow, InfoValue};
use crate::input::Texts;

fn label(field: InfoField) -> (RowId, &'static str) {
    match field {
        InfoField::FileName => (RowId::ImageInfoName, "image_info_name"),
        InfoField::Format => (RowId::ImageInfoFormat, "image_info_format"),
        InfoField::Size => (RowId::ImageInfoSize, "image_info_size"),
        InfoField::FileSize => (RowId::ImageInfoFileSize, "image_info_file_size"),
        InfoField::Frames => (RowId::ImageInfoFrames, "image_info_frames"),
        InfoField::Taken => (RowId::ImageInfoTaken, "image_info_taken"),
        InfoField::Camera => (RowId::ImageInfoCamera, "image_info_camera"),
        InfoField::Lens => (RowId::ImageInfoLens, "image_info_lens"),
        InfoField::Exposure => (RowId::ImageInfoExposure, "image_info_exposure"),
        InfoField::Focal => (RowId::ImageInfoFocal, "image_info_focal"),
        InfoField::Location => (RowId::ImageInfoLocation, "image_info_location"),
        InfoField::Triangles => (RowId::ImageInfoTriangles, "info_model_triangles"),
        InfoField::Vertices => (RowId::ImageInfoVertices, "info_model_vertices"),
        InfoField::Points => (RowId::ImageInfoPoints, "info_model_points"),
        InfoField::Parts => (RowId::ImageInfoParts, "info_model_parts"),
        InfoField::Textures => (RowId::ImageInfoTextures, "info_model_textures"),
        InfoField::MissingFiles => (RowId::ImageInfoMissingFiles, "info_model_missing"),
    }
}

/// Read-only rows. A location is only said to be there, never shown.
pub fn image_info_rows(rows: &[InfoRow], text: Texts) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let (id, key) = label(row.field);
            let value = match &row.value {
                InfoValue::Text(text) => text.clone(),
                InfoValue::Present => text("image_info_location_present").to_owned(),
            };
            Row::info(id, text(key), value)
        })
        .collect()
}

#[cfg(test)]
mod tests;
