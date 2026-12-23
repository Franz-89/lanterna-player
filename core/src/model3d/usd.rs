//! Universal Scene Description (`.usdz`, `.usdc`, `.usda`, `.usd`): view only, read by code of our own.
//!
//! - `crate_file.rs` and `crate_value.rs` read the binary layer format (sections, path tree,
//!   values decoded when asked, arrays straight from the file bytes); `coding.rs` has its LZ4 and
//!   integer codings. `text.rs` and `text_value.rs` read the text format into the same `layer.rs`
//!   model of specs and fields.
//! - `stage.rs` composes layers: sublayers, references and payloads inside the package (or beside a
//!   loose file), inherits, specializes and variant selections, with limits on layers, prims and
//!   work. `walk.rs` resolves transforms, visibility, purpose, material and skeleton bindings and
//!   makes one item (a shape and a matrix) for each drawable prim; point instancers expand into
//!   items.
//! - `geometry.rs` builds a mesh shape (any primvar interpolation, indices, fans for polygons,
//!   geometry subsets as material runs), `shapes.rs` the implicit prims, `skin.rs` linear blend
//!   skinning at the first sample of the animation, `material.rs` UsdPreviewSurface materials.
//! - Time samples are read at their earliest time. The scene's up axis is the stage's `upAxis`.

#![allow(dead_code)]

mod assets;
mod coding;
mod crate_file;
mod crate_value;
#[cfg(test)]
mod encoder;
mod geometry;
mod layer;
mod material;
mod shapes;
mod skin;
mod stage;
mod text;
mod text_value;
mod walk;
mod xform;
#[allow(clippy::duplicate_mod)]
#[path = "threemf/zip.rs"]
mod zip;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use rayon::prelude::*;

use super::error::ModelError;
use super::format::ModelFormat;
use super::mesh::MeshBuild;
use super::place::{Instance, Placement, Shape, assemble};
use super::scene::{Scene, UpAxis, Warning};
use assets::{Assets, LAYER_LIMIT, Place};
use layer::Value;
use stage::Stage;
use walk::{Task, Walk};

/// True when the bytes are a usdz package: a ZIP whose first usable entry is a USD layer.
pub(super) fn is_package(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK") && zip::Package::open(bytes).is_ok_and(|p| first_layer(&p).is_some())
}

fn first_layer(package: &zip::Package) -> Option<String> {
    package
        .names()
        .find(|n| {
            let n = n.to_ascii_lowercase();
            !n.ends_with('/') && [".usd", ".usda", ".usdc"].iter().any(|e| n.ends_with(e))
        })
        .map(str::to_string)
}

fn skipped(out: &mut Vec<Warning>, what: &str, count: usize) {
    if count > 0 {
        out.push(Warning::Skipped {
            what: what.into(),
            count,
        });
    }
}

pub(super) fn load(bytes: &[u8], base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    let (assets, root, place) = if bytes.starts_with(b"PK") {
        let package = zip::Package::open(bytes)?;
        let name = first_layer(&package)
            .ok_or_else(|| ModelError::malformed("the USDZ package has no USD layer"))?;
        let root = package
            .read(&name, LAYER_LIMIT)?
            .ok_or_else(|| ModelError::malformed("the USDZ package has no USD layer"))?;
        (Assets::new(Some(package)), root, Place::Package(name))
    } else {
        let place = match base_dir {
            Some(dir) => Place::File(dir.join("root.usd")),
            None => Place::Package(String::new()),
        };
        (Assets::new(None), bytes.to_vec(), place)
    };
    let mut stage = Stage::open(assets, root, place)?;
    let up = match stage.root_layer().field(stage.root_layer().root, "upAxis") {
        Some(Value::S(s)) if s.eq_ignore_ascii_case("z") => UpAxis::Z,
        _ => UpAxis::Y,
    };
    let big = stage.layer_bytes > 512 << 10;
    let mut walk = Walk::new(&mut stage);
    walk.run();
    let Walk {
        materials,
        tasks,
        items,
        poses,
        points,
        left,
        ..
    } = walk;
    let poses = poses.into_iter().map(|(p, _)| p).collect::<Vec<_>>();

    // Every distinct shape once, on all cores when the scene is big.
    let make = |task: &Task| -> Result<(Option<Shape>, usize), ModelError> {
        match task {
            Task::Shape(p) => Ok((shapes::build(p), 0)),
            Task::Mesh { job, pose } => {
                let skinned = pose.and_then(|i| skin::apply(&stage, job.prim, &poses[i]));
                Ok(geometry::build(&stage, job, skinned)?
                    .map_or((None, 0), |b| (Some(b.shape), b.degenerate)))
            }
        }
    };
    let built: Vec<(Option<Shape>, usize)> = if big && tasks.len() > 1 {
        tasks.par_iter().map(make).collect::<Result<_, _>>()?
    } else {
        tasks.iter().map(make).collect::<Result<_, _>>()?
    };
    let degenerate: usize = built.iter().map(|b| b.1).sum();

    let mut build = MeshBuild::new(ModelFormat::Gltf, up);
    let instances: Vec<Instance> = items
        .iter()
        .filter_map(|item| {
            let shape = built.get(item.task)?.0.as_ref()?;
            Some(Instance {
                shape,
                placement: Placement::new(xform::to_f32(&item.matrix)),
                slots: item.slots.clone(),
            })
        })
        .collect();
    if !instances.is_empty() {
        assemble(&instances, &mut build)?;
    }
    drop(instances);
    build.points = points;
    let counts = &materials.counts;
    let mut warnings = Vec::new();
    for name in stage
        .notes
        .missing
        .iter()
        .chain(&materials.missing)
        .take(16)
    {
        warnings.push(Warning::MissingFile(PathBuf::from(name)));
    }
    skipped(
        &mut warnings,
        "faces with fewer than three corners",
        degenerate,
    );
    skipped(&mut warnings, "curves", left.curves);
    skipped(
        &mut warnings,
        "references and payloads that could not be followed",
        stage.notes.unresolved,
    );
    skipped(
        &mut warnings,
        "layers that could not be read",
        stage.notes.unreadable,
    );
    skipped(
        &mut warnings,
        "skinned meshes without a usable skeleton",
        left.skin_failed,
    );
    skipped(
        &mut warnings,
        "roughness or metalness images that are not one image",
        counts.separate_metal,
    );
    skipped(
        &mut warnings,
        "opacity images that are not the alpha of the colour image",
        counts.opacity_images,
    );
    skipped(
        &mut warnings,
        "occlusion images with another channel",
        counts.other_channels,
    );
    skipped(
        &mut warnings,
        "images in formats that are not read",
        counts.unsupported_images,
    );
    skipped(&mut warnings, "textures over the limit", counts.too_many);
    if stage.notes.over_budget || left.over_budget {
        skipped(&mut warnings, "parts of a scene over the limits", 1);
    }
    build.warnings = warnings;
    build.materials = materials.list;
    build.textures = materials.textures;
    build.finish()
}
