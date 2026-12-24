//! The compressed glTF samples and the plain variant each is compared with (`samples/models/gltf/`).

use std::path::{Path, PathBuf};

/// (model folder, compressed variant, plain variant): the file of each is `<model>.gltf` or `.glb`.
pub const PAIRS: &[(&str, &str, &str)] = &[
    ("Duck", "glTF-Draco", "glTF-Binary"),
    ("Lantern", "glTF-Draco", "glTF-Binary"),
    ("CesiumMilkTruck", "glTF-Draco", "glTF-Binary"),
    ("VirtualCity", "glTF-Draco", "glTF-Binary"),
    ("BrainStem", "glTF-Meshopt", "glTF-Binary"),
    ("BrainStem", "glTF-Meshopt-EXT", "glTF-Binary"),
    ("DragonAttenuation", "glTF-Meshopt", "glTF-Binary"),
    ("CarConcept", "glTF-KTX-BasisU-Draco", "glTF-Binary"),
    ("CarConcept", "glTF-WEBP", "glTF-Binary"),
    ("StainedGlassLamp", "glTF-KTX-BasisU", "glTF"),
    ("FlightHelmet", "glTF-KTX-BasisU", "glTF"),
    ("Avocado", "glTF-Quantized", "glTF-Binary"),
];

/// The `.gltf` or `.glb` file of a variant inside the `samples/models` folder `models`.
pub fn file_of(models: &Path, model: &str, variant: &str) -> Option<PathBuf> {
    let dir = models.join("gltf").join(model).join(variant);
    ["gltf", "glb"]
        .iter()
        .map(|e| dir.join(format!("{model}.{e}")))
        .find(|p| p.is_file())
}
