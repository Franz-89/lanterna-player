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
