//! Load times of the 3D model loaders over `samples/models/`. Ignored by default:
//! `cargo test -p lanterna-core --release --test model3d_bench -- --ignored --nocapture`
//! (`LANTERNA_MODELS` names another folder).

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use lanterna_core::model3d::{self, EXTENSIONS};

const RUNS: usize = 3;

fn models_dir() -> PathBuf {
    std::env::var_os("LANTERNA_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| common::paths::repo_root().join("samples").join("models"))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "benchmark: needs samples/models/"]
fn load_times() {
    let dir = models_dir();
    if !dir.is_dir() {
        eprintln!(
            "SKIPPED: {} missing (see the 3D model samples in docs/plans)",
            dir.display()
        );
        return;
    }
    let mut files = Vec::new();
    walk(&dir, &mut files);
    println!(
        "{:<60} {:>6} {:>8} {:>10} {:>9}",
        "file", "format", "MB", "triangles", "best ms"
    );
    let mut errors = Vec::new();
    for path in files {
        let name = path
            .strip_prefix(&dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        let mb = std::fs::metadata(&path).map_or(0.0, |m| m.len() as f64 / 1e6);
        let mut best = f64::MAX;
        let mut result = None;
        for _ in 0..RUNS {
            let start = Instant::now();
            let loaded = model3d::load(&path);
            best = best.min(start.elapsed().as_secs_f64() * 1e3);
            let failed = loaded.is_err();
            result = Some(loaded);
            if failed {
                break;
            }
        }
        match result {
            Some(Ok(scene)) => println!(
                "{name:<60} {:>6} {mb:>8.1} {:>10} {best:>9.1}",
                format!("{:?}", scene.format),
                scene.triangle_count()
            ),
            Some(Err(e)) => {
                println!("{name:<60} ERROR {e}");
                errors.push(format!("{name}: {e}"));
            }
            None => {}
        }
    }
    if !errors.is_empty() {
        println!("\n{} file(s) did not load:", errors.len());
        for e in &errors {
            println!("  {e}");
        }
    }
}

/// A closed torus of about one million triangles as a binary STL, built in memory.
fn synthetic_stl(rings: usize, sides: usize) -> Vec<u8> {
    let point = |i: usize, j: usize| {
        let (u, v) = (
            (i % rings) as f32 / rings as f32 * std::f32::consts::TAU,
            (j % sides) as f32 / sides as f32 * std::f32::consts::TAU,
        );
        let r = 10.0 + 3.0 * v.cos();
        [r * u.cos(), r * u.sin(), 3.0 * v.sin()]
    };
    let mut out = vec![0u8; 80];
    out.extend_from_slice(&((rings * sides * 2) as u32).to_le_bytes());
    for i in 0..rings {
        for j in 0..sides {
            let (a, b, c, d) = (
                point(i, j),
                point(i + 1, j),
                point(i + 1, j + 1),
                point(i, j + 1),
            );
            for tri in [[a, b, c], [a, c, d]] {
                out.extend_from_slice(&[0u8; 12]);
                for p in tri {
                    for f in p {
                        out.extend_from_slice(&f.to_le_bytes());
                    }
                }
                out.extend_from_slice(&[0u8; 2]);
            }
        }
    }
    out
}

#[test]
#[ignore = "benchmark: synthetic binary STL of 1 M triangles"]
fn synthetic_stl_1m() {
    let bytes = synthetic_stl(1000, 500);
    let mut best = f64::MAX;
    let mut tris = 0;
    for _ in 0..20 {
        let start = Instant::now();
        let scene = model3d::load_bytes(&bytes, model3d::ModelFormat::Stl, None).unwrap();
        best = best.min(start.elapsed().as_secs_f64() * 1e3);
        tris = scene.triangle_count();
    }
    println!("synthetic binary STL: {tris} triangles, best {best:.1} ms");
}
