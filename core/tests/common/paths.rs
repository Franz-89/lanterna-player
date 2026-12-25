//! Repository paths shared by the test targets.

use std::path::{Path, PathBuf};

/// The repository root (the folder that holds `core/`).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("core/ has a parent")
        .to_path_buf()
}

/// A file of the sample set. With `honor_override`, `LANTERNA_SAMPLES` names the sample folder; the
/// player suites do, the cast suites always read `samples/` of the repository.
pub fn sample(name: &str, honor_override: bool) -> PathBuf {
    let dir = honor_override
        .then(|| std::env::var_os("LANTERNA_SAMPLES").map(PathBuf::from))
        .flatten()
        .unwrap_or_else(|| repo_root().join("samples"));
    dir.join(name)
}

/// True when the sample exists; otherwise prints why the test is skipped.
pub fn sample_or_skip(name: &str, honor_override: bool) -> bool {
    let ok = sample(name, honor_override).is_file();
    if !ok {
        eprintln!("SKIPPED: sample {name} missing (run tools/make-samples.sh)");
    }
    ok
}

/// The `ffmpeg` of the real-tool tests; without one, prints that they are skipped.
// The unit tests take this file too, for the paths alone.
#[allow(dead_code)]
pub fn ffmpeg() -> Option<PathBuf> {
    // On Linux there is no bundled ffmpeg: use the one on PATH.
    let found = if cfg!(windows) {
        repo_root().join("vendor/libmpv/ffmpeg.exe")
    } else if cfg!(target_os = "macos") {
        repo_root().join("vendor/libmpv/ffmpeg")
    } else {
        std::env::var_os("PATH")
            .and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("ffmpeg"))
                    .find(|c| c.is_file())
            })
            .unwrap_or_default()
    };
    if !found.is_file() {
        eprintln!("SKIPPED: ffmpeg is missing");
        return None;
    }
    Some(found)
}
