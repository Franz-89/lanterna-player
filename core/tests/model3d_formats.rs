//! Compressed glTF files against their plain variants in `samples/models/gltf/`: the same triangles
//! and bounds, and the load and texture decode times of both. Ignored by default (needs the samples):
//! `cargo test -p lanterna-core --release --test model3d_formats -- --ignored --nocapture`
//! (`LANTERNA_MODELS` names another folder).

mod common;

use std::path::PathBuf;
use std::time::Instant;

use lanterna_core::model3d::{self, Scene};

fn models_dir() -> PathBuf {
    std::env::var_os("LANTERNA_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| common::paths::repo_root().join("samples").join("models"))
}

fn best_ms<T>(runs: usize, mut f: impl FnMut() -> T) -> (f64, T) {
    let mut best = f64::MAX;
    let mut last = None;
    for _ in 0..runs {
        let t = Instant::now();
        let value = f();
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
        last = Some(value);
    }
    (best, last.expect("at least one run"))
}

/// The mean absolute difference per channel (0..255) between the textures of two scenes, which list
/// the same images in the same order; `None` when they do not.
fn texture_error(a: &Scene, b: &Scene) -> Option<f64> {
    let (a, b) = (
        model3d::decode_all(&a.textures),
        model3d::decode_all(&b.textures),
    );
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let (mut sum, mut n) = (0u64, 0u64);
    for (x, y) in a.iter().zip(&b) {
        let (x, y) = (x.as_ref().ok()?, y.as_ref().ok()?);
        if (x.width, x.height) != (y.width, y.height) {
            return None;
        }
        sum += x
            .rgba
            .iter()
            .zip(&y.rgba)
            .map(|(p, q)| u64::from(p.abs_diff(*q)))
            .sum::<u64>();
        n += x.rgba.len() as u64;
    }
    Some(sum as f64 / n as f64)
}

fn diagonal(scene: &Scene) -> f32 {
    let (a, b) = (scene.bounds.min, scene.bounds.max);
    (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f32>().sqrt()
}

#[test]
#[ignore = "needs samples/models/gltf (see samples/models/MANIFEST.md)"]
fn compressed_variants_match_the_plain_ones() {
    println!(
        "{:<34} {:>9} {:>9} {:>9} {:>9} {:>9} {:>10} {:>8}",
        "model / variant",
        "tris",
        "load ms",
        "plain ms",
        "tex ms",
        "plain tex",
        "bounds err",
        "tex err"
    );
    let mut checked = 0;
    for &(model, variant, plain) in common::formats::PAIRS {
        let dir = models_dir();
        let (Some(a), Some(b)) = (
            common::formats::file_of(&dir, model, variant),
            common::formats::file_of(&dir, model, plain),
        ) else {
            println!("{model} / {variant}: SKIPPED (files missing)");
            continue;
        };
        let (load_ms, scene) = best_ms(5, || model3d::load(&a));
        let scene = scene.unwrap_or_else(|e| panic!("{model} / {variant}: {e}"));
        let (plain_ms, reference) = best_ms(5, || model3d::load(&b));
        let reference = reference.unwrap_or_else(|e| panic!("{model} / {plain}: {e}"));
        let decode = |s: &Scene| {
            best_ms(3, || {
                model3d::decode_all(&s.textures)
                    .into_iter()
                    .filter(|t| t.is_err())
                    .count()
            })
        };
        let (tex_ms, failed) = decode(&scene);
        let (plain_tex_ms, plain_failed) = decode(&reference);
        assert_eq!(
            failed, 0,
            "{model} / {variant}: textures that do not decode"
        );
        assert_eq!(
            plain_failed, 0,
            "{model} / {plain}: textures that do not decode"
        );
        assert_eq!(
            scene.triangle_count(),
            reference.triangle_count(),
            "{model} / {variant}: triangles"
        );
        let diag = diagonal(&reference);
        let err = (0..3)
            .flat_map(|i| {
                [
                    (scene.bounds.min[i] - reference.bounds.min[i]).abs(),
                    (scene.bounds.max[i] - reference.bounds.max[i]).abs(),
                ]
            })
            .fold(0.0f32, f32::max)
            / diag;
        assert!(err < 2e-3, "{model} / {variant}: bounds differ by {err}");
        let tex_err =
            texture_error(&scene, &reference).map_or("-".to_string(), |e| format!("{e:.2}"));
        println!(
            "{:<34} {:>9} {load_ms:>9.1} {plain_ms:>9.1} {tex_ms:>9.1} {plain_tex_ms:>9.1} {err:>10.5} {tex_err:>8}",
            format!("{model} / {variant}"),
            scene.triangle_count()
        );
        checked += 1;
    }
    assert!(checked > 0, "no pair was found");
}
