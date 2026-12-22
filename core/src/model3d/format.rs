//! Model file formats: extension lookup and content sniffing.

use std::path::Path;

/// A model file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelFormat {
    Obj,
    Stl,
    Ply,
    Gltf,
    Glb,
}

/// File extensions of the supported formats, lowercase and without the dot.
pub const EXTENSIONS: &[&str] = &["obj", "stl", "ply", "gltf", "glb"];

impl ModelFormat {
    fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "obj" => Some(Self::Obj),
            "stl" => Some(Self::Stl),
            "ply" => Some(Self::Ply),
            "gltf" => Some(Self::Gltf),
            "glb" => Some(Self::Glb),
            _ => None,
        }
    }
}

/// The format a path's extension names, ignoring case.
pub fn format_of_path(path: &Path) -> Option<ModelFormat> {
    ModelFormat::from_extension(path.extension()?.to_str()?)
}

/// The format of a file from its first bytes. Binary markers win over the extension (a `.gltf` that
/// holds a glb loads as a glb); a text format without a marker (OBJ, STL) is what the extension says.
/// Without an extension, a `solid` start or the exact binary STL size means STL.
pub fn sniff(bytes: &[u8], by_extension: Option<ModelFormat>) -> Option<ModelFormat> {
    if bytes.starts_with(b"glTF") {
        return Some(ModelFormat::Glb);
    }
    if bytes.starts_with(b"ply\n") || bytes.starts_with(b"ply\r\n") {
        return Some(ModelFormat::Ply);
    }
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if text.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        return Some(ModelFormat::Gltf);
    }
    if by_extension.is_some() {
        return by_extension;
    }
    if text.starts_with(b"solid") || super::stl::is_exact_binary(bytes) {
        return Some(ModelFormat::Stl);
    }
    None
}

#[cfg(test)]
mod tests;
