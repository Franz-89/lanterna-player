//! The CPU still picture of the sample models (`samples/models/`). Ignored by default:
//! `cargo test -p lanterna-core --release --test model3d_still -- --ignored --nocapture`
//! writes `samples/_render/still_<name>.png` (`LANTERNA_RENDER_OUT` names another folder,
//! `LANTERNA_MODELS` another model folder) and prints the time of the picture (best of 5) and of
//! loading the model.

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use lanterna_core::model3d::{self, render_still};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

const SHOTS: &[(&str, &str)] = &[
    ("duck", "gltf/Duck/glTF-Binary/Duck.glb"),
    ("avocado", "gltf/Avocado/glTF-Binary/Avocado.glb"),
    ("helmet", "gltf/DamagedHelmet/glTF-Binary/DamagedHelmet.glb"),
    ("lantern", "gltf/Lantern/glTF-Binary/Lantern.glb"),
    ("sponza", "gltf/Sponza/glTF/Sponza.gltf"),
    ("sponza_obj", "casual-effects/crytek_sponza/sponza.obj"),
    (
        "cornell",
        "casual-effects/CornellBox/CornellBox-Original.obj",
    ),
    ("benchy", "stl/3DBenchy.stl"),
    ("bunny", "obj/stanford-bunny.obj"),
    ("suzanne", "obj/suzanne.obj"),
    ("dragon", "stanford/dragon_recon/dragon_vrip.ply"),
    ("cloud_eagle", "points/open3d/EaglePointCloud.ply"),
    ("cloud_canyon", "points/open3d/canyon.ply"),
    ("cloud_flowers", "points/splat-flowers/flowers_1.ply"),
    ("cloud_5m", "points/synthetic/surface-5m.ply"),
];

fn write_png(path: &Path, rgb: &[u8], width: u32, height: u32) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(rgb)
        .unwrap();
}

#[test]
#[ignore = "pictures and timings: needs samples/models/"]
fn render_samples() {
    let root = common::paths::repo_root().join("samples");
    let models = std::env::var_os("LANTERNA_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("models"));
    let out = std::env::var_os("LANTERNA_RENDER_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("_render"));
    if !models.is_dir() {
        eprintln!("SKIPPED: {} missing", models.display());
        return;
    }
    std::fs::create_dir_all(&out).unwrap();
    for (name, file) in SHOTS {
        let path = models.join(file);
        if !path.is_file() {
            eprintln!("{name:<12} skipped: {} is missing", path.display());
            continue;
        }
        let t = Instant::now();
        let scene = model3d::load(&path).unwrap();
        let load_ms = t.elapsed().as_secs_f64() * 1e3;
        let mut best = f64::MAX;
        let mut image = render_still(&scene, WIDTH, HEIGHT);
        for _ in 0..5 {
            let t = Instant::now();
            image = render_still(&scene, WIDTH, HEIGHT);
            best = best.min(t.elapsed().as_secs_f64() * 1e3);
        }
        write_png(
            &out.join(format!("still_{name}.png")),
            &image.rgb,
            image.width,
            image.height,
        );
        println!(
            "{name:<12} {:>9} triangles  load {load_ms:>8.1} ms  still {best:>7.1} ms",
            scene.triangle_count()
        );
    }
}
