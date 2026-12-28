//! The stand-in for Blender of the unit and integration tests (`tests/fixtures/model3d/fake_blender.rs`).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = include_str!("../fixtures/model3d/fake_blender.rs");

/// The program, with the data folder `version` beside it when there is one. It is built once for each
/// source, in the build folder of Cargo, where every later run finds it.
pub fn build(version: Option<&str>) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    (SOURCE, version).hash(&mut hasher);
    let name = format!("fake-blender-{:016x}", hasher.finish());
    let dir = Path::new(env!("OUT_DIR")).join(&name);
    let program = if cfg!(windows) {
        "blender.exe"
    } else {
        "blender"
    };
    if !dir.is_dir() {
        // Under its name only once it is whole: another test process may be at it too.
        let new = dir.with_file_name(format!("{name}.{}", std::process::id()));
        std::fs::create_dir_all(&new).unwrap();
        let source = new.join("fake_blender.rs");
        std::fs::write(&source, SOURCE).unwrap();
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let built = Command::new(rustc)
            .args(["--edition", "2021", "-o"])
            .arg(new.join(program))
            .arg(&source)
            .status()
            .expect("rustc");
        assert!(built.success());
        if let Some(version) = version {
            std::fs::create_dir(new.join(version)).unwrap();
        }
        if let Err(e) = std::fs::rename(&new, &dir) {
            assert!(dir.is_dir(), "{}: {e}", dir.display());
            std::fs::remove_dir_all(&new).unwrap();
        }
    }
    dir.join(program)
}
