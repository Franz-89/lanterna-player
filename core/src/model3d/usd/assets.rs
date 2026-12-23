//! The files a scene is made of: the layers and images inside a package, or beside a loose
//! file. A name in a file is never trusted: inside a package it is looked up in the package only,
//! and beside a file it goes through `resource.rs`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::zip::Package;
use crate::model3d::resource;
use crate::model3d::scene::TextureSource;

/// Largest layer read.
pub(super) const LAYER_LIMIT: u64 = 1 << 30;

/// Where a layer or an image is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Place {
    /// The name of an entry of the package.
    Package(String),
    File(PathBuf),
}

impl Place {
    /// The folder names inside this place are relative to.
    pub fn folder(&self) -> Place {
        match self {
            Place::Package(name) => {
                Place::Package(name.rsplit_once('/').map_or("", |(d, _)| d).to_string())
            }
            Place::File(p) => Place::File(p.parent().map(Path::to_path_buf).unwrap_or_default()),
        }
    }
}

pub(super) struct Assets<'a> {
    package: Option<Package<'a>>,
    /// Images read from the package, shared between the textures that use them.
    images: HashMap<String, Arc<[u8]>>,
}

/// `dir/name` with `.` and `..` folded away; `None` when the name climbs out of the package.
fn join(dir: &str, name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts: Vec<&str> = if name.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

impl<'a> Assets<'a> {
    pub fn new(package: Option<Package<'a>>) -> Self {
        Self {
            package,
            images: HashMap::new(),
        }
    }

    pub fn package(&self) -> Option<&Package<'a>> {
        self.package.as_ref()
    }

    /// The place `name` (written in a file at `from`) refers to, when it exists.
    pub fn resolve(&self, from: &Place, name: &str) -> Option<Place> {
        let name = name.trim();
        if name.is_empty() || name.contains('\0') {
            return None;
        }
        match (from.folder(), &self.package) {
            (Place::Package(dir), Some(pkg)) => {
                // Relative to the file, then from the root of the package.
                let beside = join(&dir, name)?;
                if pkg.contains(&beside) {
                    return Some(Place::Package(beside));
                }
                let root = join("", name)?;
                pkg.contains(&root).then_some(Place::Package(root))
            }
            (Place::File(dir), _) => resource::resolve(&dir, name)
                .filter(|p| resource::is_file(p))
                .map(Place::File),
            _ => None,
        }
    }

    /// The bytes of a layer.
    pub fn read_layer(&self, place: &Place) -> Option<Vec<u8>> {
        match place {
            Place::Package(name) => self
                .package
                .as_ref()?
                .read(name, LAYER_LIMIT)
                .ok()
                .flatten(),
            Place::File(path) => resource::read(path, LAYER_LIMIT).ok(),
        }
    }

    /// The source of a texture image.
    pub fn image(&mut self, place: &Place) -> Option<TextureSource> {
        match place {
            Place::Package(name) => {
                if let Some(bytes) = self.images.get(name) {
                    return Some(TextureSource::Embedded {
                        bytes: bytes.clone(),
                        mime: None,
                    });
                }
                let bytes: Arc<[u8]> = Arc::from(
                    self.package
                        .as_ref()?
                        .read(name, resource::TEXTURE_LIMIT)
                        .ok()
                        .flatten()?,
                );
                self.images.insert(name.clone(), bytes.clone());
                Some(TextureSource::Embedded { bytes, mime: None })
            }
            Place::File(path) => Some(TextureSource::File(path.clone())),
        }
    }
}
