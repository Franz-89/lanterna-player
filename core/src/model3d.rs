//! 3D models: loading OBJ, STL, PLY, glTF, FBX, 3MF and Blender files into a [`Scene`] that a renderer uploads as it is.
//!
//! One file per concern: `scene` (the data), `format` (extensions and sniffing), one loader per
//! format, `normals` (missing normals), `mesh` (what the loaders of plain triangle meshes share),
//! `texture` (decoding images after the scene is shown).

pub mod blend;
pub mod camera;
pub mod gl;
pub mod math;
pub mod shader;
pub mod slots;

pub(crate) mod blender;
mod color;
mod error;
mod fbx;
mod format;
mod frame;
mod gltf;
mod layers;
mod mesh;
mod normals;
mod obj;
mod place;
mod plan;
mod ply;
mod points;
mod resource;
mod scan;
mod scene;
mod still;
mod stl;
mod texture;
mod texture_stream;
mod threemf;
mod usd;
mod zip;

use std::path::Path;

pub use blender::{
    BlenderCommand, BlenderLookup, ModifierNotice, NoticeReason, PREPARING_HOLD,
    installed as installed_blender, is_blend_path, modifier_notice,
};
pub use camera::OrbitCamera;
pub use error::ModelError;
pub use format::{EXTENSIONS, ModelFormat, format_of_path, sniff};
pub use frame::{BACKGROUND, ModelFrame, light_for_view};
pub use layers::{ModelLayer, ModelLayers};
pub use math::{DepthRange, Mat3, Mat4};
pub use plan::{Blended, DrawPlan, Run};
pub use points::{
    CloudInfo, MAX_POINTS, MIN_BUDGET, MOVING_BUDGET, Point, SPREAD_ABOVE, drawn as points_drawn,
    ramp_level,
};
pub use scene::{
    AlphaMode, Bounds, Combine, Fill, Material, Part, Relief, Scene, Shadow, Slot, Texture,
    TextureNeed, TextureRef, TextureRole, TextureSource, TextureTransform, UpAxis, Vertex, Warning,
    Wrap,
};
pub use slots::{Placeholder, SlotBinding};
pub use still::{MAX_SIDE as STILL_MAX_SIDE, StillImage, home_frame, render_frame, render_still};
pub use texture::{DecodedTexture, decode_all, decode_scene_texture, decode_texture};
pub use texture_stream::{StreamedTexture, TextureStream, fit_to_limit};

/// Reads and parses a model file. The format comes from the content, with the extension as the
/// tie-breaker for the text formats; relative files (textures, a `.bin`) resolve against the
/// file's folder.
pub fn load(path: &Path) -> Result<Scene, ModelError> {
    let bytes = std::fs::read(path)?;
    let format = sniff(&bytes, format_of_path(path))
        .ok_or_else(|| ModelError::Unsupported("this 3D file format".into()))?;
    load_bytes(&bytes, format, path.parent())
}

/// Parses a model held in memory. `base_dir` resolves the files the model refers to.
pub fn load_bytes(
    bytes: &[u8],
    format: ModelFormat,
    base_dir: Option<&Path>,
) -> Result<Scene, ModelError> {
    match format {
        ModelFormat::Obj => obj::load(bytes, base_dir),
        ModelFormat::Stl => stl::load(bytes),
        ModelFormat::Ply => ply::load(bytes),
        ModelFormat::Gltf | ModelFormat::Glb => gltf::load(bytes, base_dir),
        ModelFormat::Fbx => fbx::load(bytes, base_dir),
        ModelFormat::ThreeMf => threemf::load(bytes),
        ModelFormat::Blend => blend::load(bytes, base_dir),
        ModelFormat::Usd | ModelFormat::Usdz => usd::load(bytes, base_dir),
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod robustness;
