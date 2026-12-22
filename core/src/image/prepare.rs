//! On-disk cache for images converted to a format libmpv can open.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::common::file_cache;
use crate::common::util::{file_key, sweep_stale_tmp};
use crate::error::{CoreError, Result};

use super::convert;
use super::format::ImageFormat;
use super::sniff::{Sniffed, sniff};

/// Bumped whenever the converter output format changes so older cached files are rebuilt.
pub(crate) const CONVERTER_VERSION: u32 = 1;
/// Maximum total size of the converted-image cache (1 GiB).
const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
/// Converted images untouched for this long are dropped on the next conversion.
const MAX_FOLDER_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
/// Leftover temporary files older than this are swept before writing a new one.
const STALE_TMP_AGE: Duration = Duration::from_secs(10 * 60);

/// Result of preparing a converted image for libmpv.
pub(crate) struct Prepared {
    pub(crate) file: PathBuf,
    pub(crate) sniffed: Sniffed,
}

/// Converts `source` into `<cache>/<file_key(source)>/picture-<CONVERTER_VERSION>.<ext>` when not
/// already cached, updates its modification time on a hit, and prunes the cache on a miss.
pub(crate) fn prepare(source: &Path, sniffed: Sniffed, cache: &Path) -> Result<Prepared> {
    prepare_with_limits(source, sniffed, cache, MAX_CACHE_BYTES, MAX_FOLDER_AGE)
}

fn prepare_with_limits(
    source: &Path,
    sniffed: Sniffed,
    cache: &Path,
    max_bytes: u64,
    max_age: Duration,
) -> Result<Prepared> {
    let key = file_key(source)?;
    let dir = cache.join(&key);
    let ext = match sniffed.format {
        ImageFormat::Cur => "ico",
        _ => "png",
    };
    let target = dir.join(format!("picture-{CONVERTER_VERSION}.{ext}"));

    if target.is_file() {
        touch_mtime(&target);
    } else {
        std::fs::create_dir_all(&dir)?;
        sweep_stale_tmp(&dir, STALE_TMP_AGE);

        let tmp = temp_path(&target);
        let converted = convert::convert(source, sniffed.format, &tmp);
        if let Err(e) = converted {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }

        if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            // Another instance may have finished converting the same file concurrently.
            if !target.is_file() {
                let _ = std::fs::remove_dir(&dir);
                return Err(e.into());
            }
        }
        file_cache::prune(cache, max_bytes, max_age, SystemTime::now(), Some(&key));
    }

    let mut out_sniffed = sniff(&target)
        .ok_or_else(|| CoreError::Io("converted image could not be sniffed".into()))?;
    out_sniffed.format = sniffed.format;
    Ok(Prepared {
        file: target,
        sniffed: out_sniffed,
    })
}

fn temp_path(target: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(tmp)
}

fn touch_mtime(path: &Path) {
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    const RED_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#;

    #[test]
    fn second_call_reuses_cached_file_without_reconverting() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let src = work.path().join("a.svg");
        std::fs::write(&src, RED_SVG).unwrap();
        let s = sniff(&src).unwrap();

        let first = prepare(&src, s, &cache).unwrap();
        assert!(first.file.is_file());
        assert_eq!(first.sniffed.format, ImageFormat::Svg);

        // Overwrite the cached PNG with another valid PNG (1x1) and backdate its mtime:
        // a cache hit returns this file intact and refreshes its mtime instead of reconverting.
        let marker = make_minimal_png();
        std::fs::write(&first.file, &marker).unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(3600);
        File::options()
            .write(true)
            .open(&first.file)
            .unwrap()
            .set_modified(old_time)
            .unwrap();

        let second = prepare(&src, s, &cache).unwrap();
        assert_eq!(second.file, first.file);
        assert_eq!(std::fs::read(&second.file).unwrap(), marker);
        let new_mtime = std::fs::metadata(&second.file).unwrap().modified().unwrap();
        assert!(new_mtime > old_time);
    }

    #[test]
    fn changed_source_gets_a_new_cache_key() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let src = work.path().join("a.svg");
        std::fs::write(&src, RED_SVG).unwrap();
        let s = sniff(&src).unwrap();

        let first = prepare(&src, s, &cache).unwrap();
        std::fs::write(&src, format!("{RED_SVG}<!-- changed -->")).unwrap();
        let second = prepare(&src, s, &cache).unwrap();
        assert_ne!(first.file, second.file);
    }

    #[test]
    fn failed_conversion_leaves_no_file_and_no_empty_folder() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let bad = work.path().join("bad.svg");
        std::fs::write(&bad, b"<svg><broken>").unwrap();
        let s = sniff(&bad).unwrap();

        assert!(prepare(&bad, s, &cache).is_err());
        let entries: Vec<_> = std::fs::read_dir(&cache)
            .map(|rd| rd.flatten().collect())
            .unwrap_or_default();
        assert!(entries.is_empty(), "cache should be empty: {entries:?}");
    }

    #[test]
    fn pruning_keeps_the_current_folder_even_when_over_limit() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let old_dir = cache.join("00000000000000aa");
        std::fs::create_dir_all(&old_dir).unwrap();
        let old_file = old_dir.join("picture-1.png");
        std::fs::write(&old_file, vec![0u8; 2048]).unwrap();
        let old_time = SystemTime::now() - Duration::from_secs(7200);
        File::options()
            .write(true)
            .open(&old_file)
            .unwrap()
            .set_modified(old_time)
            .unwrap();

        let src = work.path().join("a.svg");
        std::fs::write(&src, RED_SVG).unwrap();
        let s = sniff(&src).unwrap();

        // Limit is 1 byte: the newly converted file alone is over the limit, yet its folder stays
        // while the older folder is dropped.
        let prepared = prepare_with_limits(&src, s, &cache, 1, MAX_FOLDER_AGE).unwrap();
        assert!(prepared.file.is_file());
        assert!(!old_dir.exists());
    }

    fn make_minimal_png() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 1, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[1, 2, 3, 255]).unwrap();
        }
        out
    }
}
