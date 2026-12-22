//! 3D models: loading OBJ, STL, PLY and glTF files into a [`Scene`] that a renderer uploads as it is.
//!
//! One file per concern: `scene` (the data), `format` (extensions and sniffing), one loader per
//! format, `normals` (missing normals), `mesh` (what the loaders of plain triangle meshes share),
//! `texture` (decoding images after the scene is shown).

pub mod error;
pub mod format;
pub(crate) mod mesh;
pub(crate) mod normals;
pub(crate) mod scan;
pub mod scene;
pub mod texture;

mod gltf;
mod obj;
mod ply;
mod stl;

use std::path::Path;

pub use error::ModelError;
pub use format::{EXTENSIONS, ModelFormat, format_of_path, sniff};
pub use scene::{
    AlphaMode, Bounds, Material, Part, Scene, Texture, TextureRef, TextureSource, TextureTransform,
    UpAxis, Vertex, Warning, Wrap,
};
pub use texture::{DecodedTexture, decode_all, decode_texture};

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
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
