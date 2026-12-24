//! Generates what core takes from files shared by the three apps: the interface values
//! (`../shared/theme/theme.toml`, for the `theme` module), and the GLSL and HLSL text of `shaders/model.wgsl`
//! (for `model3d::shader`).

use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "../shared/build/model_shader.rs"]
mod model_shader;
#[path = "../shared/build/theme_values.rs"]
mod theme_values;

/// The sizes the controls of core read from `[sizes]`: a missing one stops the build naming the file and the key,
/// not as an unknown name deep in the generated code.
const REQUIRED_SIZES: [&str; 49] = [
    "audio_pad",
    "audio_bar_h",
    "audio_bar_pad",
    "audio_button_size",
    "audio_play_size",
    "audio_icon_size",
    "audio_play_icon_size",
    "audio_group_gap",
    "audio_volume_w",
    "bar_max_w",
    "seek_min_w",
    "bar_full_min_w",
    "bar_h",
    "bar_margin",
    "bar_pad",
    "button_size",
    "play_size",
    "slider_hit_h",
    "seek_track_h",
    "volume_track_h",
    "chapter_gap",
    "bar_button_gap",
    "bar_group_gap",
    "bar_volume_gap",
    "bar_volume_min_w",
    "bar_icon_size",
    "bar_volume_w",
    "bar_knob_hover_r",
    "bar_time_pad",
    "time_box_h",
    "bar_elapsed_min_w",
    "bar_total_min_w",
    "panel_icon_size",
    "prompt_pad_x",
    "tooltip_max_w",
    "tooltip_caption_max_w",
    "tooltip_radius",
    "tooltip_caption_h",
    "tooltip_thumb_w",
    "tooltip_thumb_max_h",
    "tooltip_pad",
    "tooltip_gap",
    "pip_bar_h",
    "pip_bar_margin",
    "pip_bar_max_w",
    "pip_bar_pad",
    "settings_control_h",
    "font_body",
    "font_small",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    write_theme(&out);
    write_model_shaders(&out);
}

fn write_theme(out: &Path) {
    println!("cargo:rerun-if-changed=../shared/build/theme_values.rs");
    let theme = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../shared/theme/theme.toml");
    theme_values::require(&theme, "sizes", &REQUIRED_SIZES);
    let values = theme_values::generate(&theme);
    write_if_changed(&out.join("theme.rs"), &values);
}

fn write_model_shaders(out: &Path) {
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
    let write = |name: &str, text: &str| write_if_changed(&out.join(name), text);
    write("model.150.vert", &shaders.glsl150.vertex.source);
    write("model.150.frag", &shaders.glsl150.fragment.source);
    write("model.es300.vert", &shaders.gles300.vertex.source);
    write("model.es300.frag", &shaders.gles300.fragment.source);
    write("points.150.vert", &shaders.points150.vertex.source);
    write("points.150.frag", &shaders.points150.fragment.source);
    write("points.es300.vert", &shaders.points_es300.vertex.source);
    write("points.es300.frag", &shaders.points_es300.fragment.source);
    write("model.hlsl", &shaders.hlsl);
    let reflection = format!(
        "{}{}{}{}",
        shaders.glsl150.rust_constants("GLSL150"),
        shaders.gles300.rust_constants("GLSL_ES300"),
        shaders.points150.rust_constants("POINTS150"),
        shaders.points_es300.rust_constants("POINTS_ES300")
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
