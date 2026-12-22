//! Generates the sizes of the controls over the video and of the panels from the values shared by the three apps
//! (`../shared/theme/theme.toml`), for `controls::sizes`.

use std::path::PathBuf;
use std::{env, fs};

#[path = "../shared/build/theme_values.rs"]
mod theme_values;

/// The sizes the controls and the panels of core read from `[sizes]`: a missing one stops the build naming the file and the key,
/// not as an unknown name deep in the generated code.
const REQUIRED_SIZES: [&str; 66] = [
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
    "settings_w",
    "settings_inset",
    "settings_pad",
    "settings_header_h",
    "settings_row_h",
    "settings_switch_row_h",
    "gear_w",
    "gear_row_h",
    "gear_pad",
    "gear_gap",
    "gear_max_h_fraction",
    "osd_w",
    "osd_pill_slack",
    "osd_pill_h",
    "osd_pad_x",
    "osd_icon",
    "osd_icon_gap",
    "font_body",
    "font_small",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/build/theme_values.rs");
    let theme = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../shared/theme/theme.toml");
    theme_values::require(&theme, "sizes", &REQUIRED_SIZES);
    let sizes = theme_values::generate(&theme, &["sizes"]);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("sizes.rs");
    fs::write(&out, sizes).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}
