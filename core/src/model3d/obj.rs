//! Wavefront OBJ with MTL materials.

use std::path::Path;

use super::error::ModelError;
use super::scene::Scene;

pub(super) fn load(_bytes: &[u8], _base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    Err(ModelError::Unsupported("OBJ files not yet".into()))
}
