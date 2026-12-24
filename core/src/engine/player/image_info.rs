//! The rows of the information panel of the loaded picture, read from its original file, or of the
//! open 3D model, built from what the loader found.

use super::*;
use crate::image::{
    ImageFormat, InfoFacts, InfoField, InfoRow, InfoValue, file_size_text, info_rows, meta,
};
use crate::model3d::{ModelFormat, Warning};

/// Missing files named in the row; the rest is a count.
const MISSING_NAMES_SHOWN: usize = 3;

impl Player {
    /// The rows an information panel shows for the loaded picture or the open 3D model (the profile
    /// field `info` says which files offer the panel), `None` while neither is open or another file
    /// loaded during the reading. A picture's rows come from its original file (not the converted
    /// copy mpv shows); nothing is locked while it is read: call it on a worker.
    pub fn image_info(&self) -> Result<Option<Vec<InfoRow>>> {
        let s = self.alive()?;
        let model = {
            let f = lock(&s.file);
            let view = lock(&s.model).clone();
            view.filter(|_| f.model_pending.is_none())
                .map(|view| (view, f.generation, lock(&s.state).path.clone()))
        };
        if let Some((view, generation, path)) = model {
            let path = path.map(PathBuf::from);
            let file_size = path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map_or(0, |m| m.len());
            let details = ModelDetails::of(&view.scene, file_size);
            let file_name = path
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned());
            let rows = model_info_rows(file_name, &details);
            let f = lock(&s.file);
            return Ok((s.model_open() && f.generation == generation).then_some(rows));
        }
        let (online, source, generation, sniffed, size) = {
            let f = lock(&s.file);
            if !f.loaded || !f.is_image() {
                return Ok(None);
            }
            let size = {
                let view = lock(&s.image_view);
                (view.is_image && view.generation == f.generation)
                    .then_some(view.image_size)
                    .flatten()
            };
            (
                f.address.is_some(),
                f.source_path(),
                f.generation,
                f.image,
                size,
            )
        };
        // A picture from an address has no file to read: only what the player knows.
        let path = (!online)
            .then(|| source.or_else(|| s.mpv.get_property_string("path").ok()))
            .flatten()
            .map(PathBuf::from);
        let facts = InfoFacts {
            file_name: path
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned()),
            format: sniffed.map(|s| s.format),
            // A drawing has no size in pixels: this one would be that of our rendering.
            size: size
                .filter(|_| sniffed.is_none_or(|s| s.format != ImageFormat::Svg))
                .map(|(w, h)| (w.round() as u32, h.round() as u32))
                .filter(|(w, h)| *w > 0 && *h > 0),
            file_size: path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len()),
            frames: sniffed.filter(|s| s.animated).and_then(|s| s.frame_count),
            exif: path.as_deref().map(meta::read).unwrap_or_default().exif,
        };
        let rows = info_rows(&facts);
        let f = lock(&s.file);
        Ok((f.loaded && f.generation == generation).then_some(rows))
    }
}

/// The rows of a 3D model: name, format, counts, textures, file size and the files that are missing.
/// A count of nothing (no textures, no readable file size) has no row.
fn model_info_rows(file_name: Option<String>, d: &ModelDetails) -> Vec<InfoRow> {
    let text = |field, value: Option<String>| {
        value.map(|value| InfoRow {
            field,
            value: InfoValue::Text(value),
        })
    };
    let count = |n: u64| (n > 0).then(|| n.to_string());
    [
        text(InfoField::FileName, file_name.filter(|n| !n.is_empty())),
        text(
            InfoField::Format,
            Some(model_format_name(d.format).to_owned()),
        ),
        text(InfoField::Triangles, count(d.triangles)),
        text(InfoField::Vertices, count(d.vertices)),
        text(InfoField::Points, count(d.points)),
        text(InfoField::Parts, count(u64::from(d.parts))),
        text(InfoField::Textures, count(u64::from(d.textures))),
        text(
            InfoField::FileSize,
            (d.file_size > 0).then(|| file_size_text(d.file_size)),
        ),
        text(InfoField::MissingFiles, missing_files_text(&d.warnings)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn model_format_name(format: ModelFormat) -> &'static str {
    match format {
        ModelFormat::Obj => "Wavefront OBJ",
        ModelFormat::Stl => "STL",
        ModelFormat::Ply => "PLY",
        ModelFormat::Gltf => "glTF 2.0",
        ModelFormat::Glb => "glTF 2.0 binary (glb)",
        ModelFormat::Fbx => "Autodesk FBX",
        ModelFormat::ThreeMf => "3MF",
        ModelFormat::Blend => "Blender",
        ModelFormat::Usd => "USD",
        ModelFormat::Usdz => "USDZ",
    }
}

/// `a.mtl, b.png, c.png (+2)`: the names of the files the model needs and cannot find, each once, the
/// first few and then how many more. `None` when nothing is missing.
fn missing_files_text(warnings: &[Warning]) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    for warning in warnings {
        if let Warning::MissingFile(path) = warning {
            let name = path
                .file_name()
                .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
                .into_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        return None;
    }
    let more = names.len().saturating_sub(MISSING_NAMES_SHOWN);
    names.truncate(MISSING_NAMES_SHOWN);
    let mut text = names.join(", ");
    if more > 0 {
        text.push_str(&format!(" (+{more})"));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(format: ModelFormat, textures: u32, warnings: Vec<Warning>) -> ModelDetails {
        ModelDetails {
            format,
            triangles: 12_345,
            vertices: 6_789,
            points: 0,
            parts: 3,
            textures,
            file_size: 3_355_443,
            warnings,
        }
    }

    fn value(rows: &[InfoRow], field: InfoField) -> Option<&str> {
        rows.iter()
            .find(|r| r.field == field)
            .and_then(|r| match &r.value {
                InfoValue::Text(t) => Some(t.as_str()),
                InfoValue::Present => None,
            })
    }

    #[test]
    fn a_model_has_its_rows_in_order() {
        let missing = |n: &str| Warning::MissingFile(PathBuf::from("dir").join(n));
        let d = details(
            ModelFormat::Glb,
            2,
            vec![
                missing("a.mtl"),
                missing("b.png"),
                missing("b.png"),
                missing("c.png"),
                missing("d.png"),
                missing("e.png"),
                Warning::IgnoredExtension("KHR_x".into()),
            ],
        );
        let rows = model_info_rows(Some("duck.glb".into()), &d);
        let fields: Vec<_> = rows.iter().map(|r| r.field).collect();
        assert_eq!(
            fields,
            [
                InfoField::FileName,
                InfoField::Format,
                InfoField::Triangles,
                InfoField::Vertices,
                InfoField::Parts,
                InfoField::Textures,
                InfoField::FileSize,
                InfoField::MissingFiles,
            ]
        );
        assert_eq!(
            value(&rows, InfoField::Format),
            Some("glTF 2.0 binary (glb)")
        );
        assert_eq!(value(&rows, InfoField::Triangles), Some("12345"));
        assert_eq!(value(&rows, InfoField::Vertices), Some("6789"));
        assert_eq!(value(&rows, InfoField::FileSize), Some("3.2 MB"));
        assert_eq!(
            value(&rows, InfoField::MissingFiles),
            Some("a.mtl, b.png, c.png (+2)")
        );
    }

    #[test]
    fn nothing_to_say_has_no_row() {
        let mut d = details(ModelFormat::Stl, 0, Vec::new());
        d.file_size = 0;
        d.parts = 0;
        let rows = model_info_rows(None, &d);
        let fields: Vec<_> = rows.iter().map(|r| r.field).collect();
        assert_eq!(
            fields,
            [InfoField::Format, InfoField::Triangles, InfoField::Vertices]
        );
        assert_eq!(value(&rows, InfoField::Format), Some("STL"));
    }

    #[test]
    fn every_format_has_a_name() {
        assert_eq!(model_format_name(ModelFormat::Obj), "Wavefront OBJ");
        assert_eq!(model_format_name(ModelFormat::Ply), "PLY");
        assert_eq!(model_format_name(ModelFormat::Gltf), "glTF 2.0");
    }
}
