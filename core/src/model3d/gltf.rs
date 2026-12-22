//! glTF 2.0 (`.gltf` and `.glb`).

use std::path::Path;

use super::error::ModelError;
use super::scene::Scene;

pub(super) fn load(_bytes: &[u8], _base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    Err(ModelError::Unsupported("glTF files not yet".into()))
}
