//! The filament colours of slicer projects (Bambu Studio, OrcaSlicer): when a mesh names no colour
//! of its own, the filament of its part (or object) colours it. Painted areas are not read.

use std::collections::HashMap;

use serde::Deserialize;

use super::super::error::ModelError;
use super::model::parse_color;
use super::xml::{Event, Xml, text};
use super::zip::Package;

/// Settings files bigger than this are not read.
const LIMIT: u64 = 4 << 20;
const OBJECTS: &str = "Metadata/model_settings.config";
const PROJECT: &str = "Metadata/project_settings.config";

#[derive(Default)]
pub(super) struct Filaments {
    /// sRGB colour of each filament, from 0.
    colors: Vec<[u8; 4]>,
    /// Extruder (from 1) of each object and each part, by id.
    object: HashMap<u32, u32>,
    part: HashMap<u32, u32>,
}

#[derive(Deserialize)]
struct Project {
    #[serde(default)]
    filament_colour: Vec<String>,
}

impl Filaments {
    pub fn read(package: &Package) -> Result<Self, ModelError> {
        let mut out = Self::default();
        let (Some(project), Some(objects)) = (
            package.read(PROJECT, LIMIT).ok().flatten(),
            package.read(OBJECTS, LIMIT).ok().flatten(),
        ) else {
            return Ok(out);
        };
        if let Ok(p) = serde_json::from_slice::<Project>(&project) {
            out.colors = p
                .filament_colour
                .iter()
                .filter_map(|c| parse_color(c.as_bytes()))
                .collect();
        }
        if out.colors.is_empty() {
            return Ok(out);
        }
        let mut xml = Xml::new(&objects);
        // (object id, part id) the metadata that follows belongs to.
        let (mut object, mut part) = (None::<u32>, None::<u32>);
        // What each open element is: 1 object, 2 part, 0 anything else.
        let mut open: Vec<u8> = Vec::new();
        while let Some(event) = xml.next().ok().flatten() {
            let (tag, empty) = match event {
                Event::Start(t) => (t, false),
                Event::Empty(t) => (t, true),
                Event::End => {
                    match open.pop() {
                        Some(1) => object = None,
                        Some(2) => part = None,
                        _ => {}
                    }
                    continue;
                }
            };
            let id = || tag.get(b"id").and_then(|v| text(v).parse::<u32>().ok());
            if !empty {
                if open.len() > 64 {
                    break;
                }
                open.push(match tag.name {
                    b"object" => 1,
                    b"part" => 2,
                    _ => 0,
                });
            }
            match tag.name {
                b"object" if !empty => object = id(),
                b"part" if !empty => part = id(),
                b"metadata" => {
                    if tag.get(b"key") == Some(&b"extruder"[..])
                        && let Some(e) = tag.get(b"value").and_then(|v| text(v).parse::<u32>().ok())
                    {
                        match (part, object) {
                            (Some(p), _) => out.part.insert(p, e),
                            (None, Some(o)) => out.object.insert(o, e),
                            _ => None,
                        };
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// The colour of a mesh object: its part's extruder, else the extruder its assembly names.
    pub fn color(&self, part: u32, assembly: Option<u32>) -> Option<[u8; 4]> {
        let extruder = self
            .part
            .get(&part)
            .copied()
            .or_else(|| assembly.and_then(|a| self.object.get(&a).copied()))
            .or_else(|| self.object.get(&part).copied())?;
        self.colors.get(extruder.checked_sub(1)? as usize).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }
}
