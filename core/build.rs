//! Translates `shaders/model.wgsl` into the GLSL and HLSL text of `model3d::shader`.

use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "../shared/build/model_shader.rs"]
mod model_shader;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shaders/model.wgsl");
    println!("cargo:rerun-if-changed=../shared/build/model_shader.rs");
    let source = fs::read_to_string("shaders/model.wgsl").expect("read shaders/model.wgsl");
    let shaders = match model_shader::generate(&source) {
        Ok(shaders) => shaders,
        Err(message) => {
            eprintln!("\nerror: the 3D model shader does not translate\n\n{message}\n");
            std::process::exit(1);
        }
    };
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let write = |name: &str, text: &str| write_if_changed(&out.join(name), text);
    write("model.150.vert", &shaders.glsl150.vertex.source);
    write("model.150.frag", &shaders.glsl150.fragment.source);
    write("model.es300.vert", &shaders.gles300.vertex.source);
    write("model.es300.frag", &shaders.gles300.fragment.source);
    write("model.hlsl", &shaders.hlsl);
    let reflection = format!(
        "{}{}",
        shaders.glsl150.rust_constants("GLSL150"),
        shaders.gles300.rust_constants("GLSL_ES300")
    );
    write("model_shader_layout.rs", &reflection);
}

/// Leaves the file alone when it already holds `text`, so a rebuild with the same shader does not
/// touch anything downstream.
fn write_if_changed(path: &Path, text: &str) {
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return;
    }
    fs::write(path, text).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}
