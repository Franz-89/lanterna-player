//! On-disk cache for images converted to a format libmpv can open.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::common::file_cache;
use crate::common::util::{file_key, sweep_stale_tmp};
use crate::error::{CoreError, Result};

use super::convert;
use super::format::ImageFormat;
use super::hdr::{self, GainMapSource, HdrScreen};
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
    /// Set for the small picture a camera file is shown through while it is developed: the size
    /// (before its orientation turns it) of the developed picture it stands for, which is the
    /// logical size of what is on screen from the first frame.
    pub(crate) sensor: Option<(u32, u32)>,
}

/// Converts `source` into `<cache>/<file_key(source)>/picture-<CONVERTER_VERSION>.<ext>` when not
/// already cached, updates its modification time on a hit, and prunes the cache on a miss.
///
/// A camera file gives the picture it can show first (see [`convert::Made`]): its embedded JPEG
/// (`picture-<v>.jpg`), a smaller one that is only a preview (`picture-<v>-preview-<w>x<h>.jpg`,
/// `sensor` set), or its development (`picture-<v>-full.png`) when it has none worth showing. The
/// development is found first once it exists.
pub(crate) fn prepare(source: &Path, sniffed: Sniffed, cache: &Path) -> Result<Prepared> {
    prepare_with_limits(
        source,
        sniffed,
        cache,
        MAX_CACHE_BYTES,
        MAX_FOLDER_AGE,
        None,
    )
}

/// Draws a drawing again with `long_side` pixels on its longer side, into
/// `picture-<CONVERTER_VERSION>-<long_side>.png` next to the picture made by [`prepare`].
pub(crate) fn prepare_sharper(
    source: &Path,
    sniffed: Sniffed,
    cache: &Path,
    long_side: u32,
) -> Result<Prepared> {
    if sniffed.format != ImageFormat::Svg {
        return Err(CoreError::Unsupported(
            "only a drawing can be drawn again with more pixels".into(),
        ));
    }
    prepare_with_limits(
        source,
        sniffed,
        cache,
        MAX_CACHE_BYTES,
        MAX_FOLDER_AGE,
        Some(long_side),
    )
}

/// Develops a camera file into `picture-<CONVERTER_VERSION>-full.png` next to the picture made by
/// [`prepare`], toned to the picture it embeds.
pub(crate) fn prepare_developed(source: &Path, sniffed: Sniffed, cache: &Path) -> Result<Prepared> {
    if sniffed.format != ImageFormat::Raw {
        return Err(CoreError::Unsupported(
            "only a camera file can be developed".into(),
        ));
    }
    let key = file_key(source)?;
    let target = cache.join(&key).join(full_name());
    if target.is_file() {
        touch_mtime(&target);
    } else {
        make_into(
            cache,
            &key,
            MAX_CACHE_BYTES,
            MAX_FOLDER_AGE,
            |tmp| convert::raw_full(source, tmp),
            |()| full_name(),
        )?;
    }
    finished(target, None, sniffed)
}

/// Makes the HDR rendering of the photo whose gain map is `gain_map` for `screen`, into
/// `picture-<CONVERTER_VERSION>-hdr-<white>-<peak>.png` in the folder of the photo; found again when
/// it is already there. `sniffed` is the photo's: the rendering keeps its orientation.
pub(crate) fn prepare_hdr(
    gain_map: &GainMapSource,
    sniffed: Sniffed,
    cache: &Path,
    screen: HdrScreen,
) -> Result<Prepared> {
    let key = file_key(&gain_map.path)?;
    let name = hdr_name(screen, sniffed.orientation);
    let target = cache.join(&key).join(&name);
    if target.is_file() {
        touch_mtime(&target);
    } else {
        make_into(
            cache,
            &key,
            MAX_CACHE_BYTES,
            MAX_FOLDER_AGE,
            |tmp| hdr::render(gain_map, screen, sniffed.orientation, tmp),
            |()| name.clone(),
        )?;
    }
    finished(target, None, sniffed)
}

/// The orientation is part of the name: the rendering carries it, and the same file can be
/// rendered with another one after its turn is saved (it is then found under another key too, but a
/// rendering made from the picture loaded before the save must not be taken for the one made after).
fn hdr_name(screen: HdrScreen, orientation: u8) -> String {
    let turned = if orientation == 1 {
        String::new()
    } else {
        format!("-o{orientation}")
    };
    format!(
        "picture-{CONVERTER_VERSION}-hdr-{}-{}{turned}.png",
        screen.white_nits as u32, screen.peak_nits as u32
    )
}

fn prepare_with_limits(
    source: &Path,
    sniffed: Sniffed,
    cache: &Path,
    max_bytes: u64,
    max_age: Duration,
    long_side: Option<u32>,
) -> Result<Prepared> {
    let key = file_key(source)?;
    let dir = cache.join(&key);
    if sniffed.format == ImageFormat::Raw {
        if let Some((file, sensor)) = cached_camera_picture(&dir) {
            touch_mtime(&file);
            return finished(file, sensor, sniffed);
        }
        let (file, made) = make_into(
            cache,
            &key,
            max_bytes,
            max_age,
            |tmp| convert::raw_first(source, tmp),
            |made| match *made {
                convert::Made::Picture => format!("picture-{CONVERTER_VERSION}.jpg"),
                convert::Made::Preview { sensor } => preview_name(sensor),
                convert::Made::Developed => full_name(),
            },
        )?;
        let sensor = match made {
            convert::Made::Preview { sensor } => Some(sensor),
            _ => None,
        };
        return finished(file, sensor, sniffed);
    }
    let ext = match sniffed.format {
        ImageFormat::Cur => "ico",
        _ => "png",
    };
    let name = match long_side {
        Some(side) => format!("picture-{CONVERTER_VERSION}-{side}.{ext}"),
        None => format!("picture-{CONVERTER_VERSION}.{ext}"),
    };
    let target = dir.join(&name);

    if target.is_file() {
        touch_mtime(&target);
    } else {
        make_into(
            cache,
            &key,
            max_bytes,
            max_age,
            |tmp| convert::convert(source, sniffed.format, tmp, long_side),
            |()| name.clone(),
        )?;
    }
    finished(target, None, sniffed)
}

/// Runs `make` to write a temporary file in the folder of `key`, then moves it to the name `name`
/// gives for what `make` returned, and prunes the cache (keeping that folder). A failure leaves
/// no file and no empty folder; a rename lost to another instance that made the same file is not
/// one.
fn make_into<T>(
    cache: &Path,
    key: &str,
    max_bytes: u64,
    max_age: Duration,
    make: impl FnOnce(&Path) -> Result<T>,
    name: impl FnOnce(&T) -> String,
) -> Result<(PathBuf, T)> {
    let dir = cache.join(key);
    std::fs::create_dir_all(&dir)?;
    sweep_stale_tmp(&dir, STALE_TMP_AGE);

    let tmp = temp_path(&dir.join("picture"));
    let made = match make(&tmp) {
        Ok(made) => made,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }
    };
    let target = dir.join(name(&made));
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        // Another instance may have finished converting the same file concurrently.
        if !target.is_file() {
            let _ = std::fs::remove_dir(&dir);
            return Err(e.into());
        }
    }
    file_cache::prune(cache, max_bytes, max_age, SystemTime::now(), Some(key));
    Ok((target, made))
}

/// The prepared picture in `file`, which `sniffed` says what format it stands for.
fn finished(file: PathBuf, sensor: Option<(u32, u32)>, sniffed: Sniffed) -> Result<Prepared> {
    let mut out_sniffed =
        sniff(&file).ok_or_else(|| CoreError::Io("converted image could not be sniffed".into()))?;
    out_sniffed.format = sniffed.format;
    Ok(Prepared {
        file,
        sniffed: out_sniffed,
        sensor,
    })
}

fn full_name() -> String {
    format!("picture-{CONVERTER_VERSION}-full.png")
}

fn preview_name((width, height): (u32, u32)) -> String {
    format!("picture-{CONVERTER_VERSION}-preview-{width}x{height}.jpg")
}

/// The first picture already made for a camera file in `dir`, and the sensor size when it is only
/// a preview: its development, else the embedded picture, else the preview.
fn cached_camera_picture(dir: &Path) -> Option<(PathBuf, Option<(u32, u32)>)> {
    for name in [full_name(), format!("picture-{CONVERTER_VERSION}.jpg")] {
        let file = dir.join(name);
        if file.is_file() {
            return Some((file, None));
        }
    }
    let prefix = format!("picture-{CONVERTER_VERSION}-preview-");
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name();
        let size = name
            .to_str()?
            .strip_prefix(&prefix)?
            .strip_suffix(".jpg")?
            .split_once('x')?;
        let sensor = (size.0.parse().ok()?, size.1.parse().ok()?);
        entry
            .path()
            .is_file()
            .then_some((entry.path(), Some(sensor)))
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
    fn a_sharper_picture_sits_next_to_the_first_one_and_is_found_again() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let src = work.path().join("a.svg");
        std::fs::write(&src, RED_SVG).unwrap();
        let s = sniff(&src).unwrap();

        let first = prepare(&src, s, &cache).unwrap();
        let sharper = prepare_sharper(&src, s, &cache, 512).unwrap();
        assert_eq!(sharper.file.parent(), first.file.parent());
        assert_eq!(
            sharper.file.file_name().unwrap().to_string_lossy(),
            format!("picture-{CONVERTER_VERSION}-512.png")
        );
        let size = |path: &Path| {
            let reader = png::Decoder::new(std::io::BufReader::new(File::open(path).unwrap()))
                .read_info()
                .unwrap();
            (reader.info().width, reader.info().height)
        };
        assert_eq!(size(&first.file), (4096, 4096));
        assert_eq!(size(&sharper.file), (512, 512));
        assert_eq!(sharper.sniffed.format, ImageFormat::Svg);

        // The second ask finds the file: it is not drawn again.
        let marker = make_minimal_png();
        std::fs::write(&sharper.file, &marker).unwrap();
        let again = prepare_sharper(&src, s, &cache, 512).unwrap();
        assert_eq!(std::fs::read(&again.file).unwrap(), marker);

        let raster = Sniffed {
            format: ImageFormat::Png,
            ..s
        };
        assert!(prepare_sharper(&src, raster, &cache, 512).is_err());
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
        let prepared = prepare_with_limits(&src, s, &cache, 1, MAX_FOLDER_AGE, None).unwrap();
        assert!(prepared.file.is_file());
        assert!(!old_dir.exists());
    }

    /// A JPEG that parses (header, one scan, EOI) with `width` x `height` pixels, and `tag` in its data.
    fn parsable_jpeg(width: u16, height: u16, tag: u8) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 17, 8];
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
        out.extend_from_slice(&[0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0, tag, 0xFF, 0xD9]);
        out
    }

    fn camera_file(dir: &Path, name: &str, embedded: &[u8]) -> PathBuf {
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        bytes.extend_from_slice(embedded);
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn raw_sniffed(path: &Path) -> Sniffed {
        let s = sniff(path).unwrap();
        assert_eq!(s.format, ImageFormat::Raw);
        s
    }

    #[test]
    fn a_camera_file_is_shown_through_its_embedded_picture_and_found_again() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let picture = parsable_jpeg(2000, 1500, 7);
        let src = camera_file(work.path(), "a.nef", &picture);
        let s = raw_sniffed(&src);

        let first = prepare(&src, s, &cache).unwrap();
        assert_eq!(
            first.file.file_name().unwrap().to_string_lossy(),
            format!("picture-{CONVERTER_VERSION}.jpg")
        );
        assert_eq!(std::fs::read(&first.file).unwrap(), picture);
        assert_eq!(first.sensor, None);
        assert_eq!(first.sniffed.format, ImageFormat::Raw);
        assert_eq!(first.sniffed.orientation, 1);

        // A second open takes the file from the cache.
        let marker = parsable_jpeg(600, 400, 9);
        std::fs::write(&first.file, &marker).unwrap();
        let second = prepare(&src, s, &cache).unwrap();
        assert_eq!(second.file, first.file);
        assert_eq!(std::fs::read(&second.file).unwrap(), marker);

        // Nothing to develop from a file that is not a camera file.
        assert!(prepare_developed(&src, s, &cache).is_err());
        let not_camera = Sniffed {
            format: ImageFormat::Svg,
            ..s
        };
        assert!(prepare_developed(&src, not_camera, &cache).is_err());
    }

    #[test]
    fn a_camera_file_with_nothing_to_show_leaves_no_file_and_no_folder() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let src = camera_file(
            work.path(),
            "thumbnail-only.nef",
            &parsable_jpeg(160, 120, 1),
        );
        assert!(prepare(&src, raw_sniffed(&src), &cache).is_err());
        let entries: Vec<_> = std::fs::read_dir(&cache)
            .map(|rd| rd.flatten().collect())
            .unwrap_or_default();
        assert!(entries.is_empty(), "cache should be empty: {entries:?}");
    }

    #[test]
    fn a_camera_files_pictures_are_found_in_the_order_development_picture_preview() {
        let work = tempfile::tempdir().unwrap();
        let cache = work.path().join("cache");
        let src = camera_file(work.path(), "b.nef", &parsable_jpeg(640, 480, 1));
        let s = raw_sniffed(&src);
        let folder = cache.join(file_key(&src).unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let preview = folder.join(format!("picture-{CONVERTER_VERSION}-preview-6000x4000.jpg"));
        std::fs::write(&preview, parsable_jpeg(1200, 800, 2)).unwrap();

        let found = prepare(&src, s, &cache).unwrap();
        assert_eq!(found.file, preview);
        assert_eq!(found.sensor, Some((6000, 4000)));

        let picture = folder.join(format!("picture-{CONVERTER_VERSION}.jpg"));
        std::fs::write(&picture, parsable_jpeg(3000, 2000, 3)).unwrap();
        let found = prepare(&src, s, &cache).unwrap();
        assert_eq!(
            (found.file.as_path(), found.sensor),
            (picture.as_path(), None)
        );

        // A development made by a worker comes first, whatever else the folder holds.
        let full = folder.join(format!("picture-{CONVERTER_VERSION}-full.png"));
        std::fs::write(&full, make_minimal_png()).unwrap();
        let found = prepare(&src, s, &cache).unwrap();
        assert_eq!((found.file.as_path(), found.sensor), (full.as_path(), None));
        assert_eq!(found.sniffed.format, ImageFormat::Raw);
        let developed = prepare_developed(&src, s, &cache).unwrap();
        assert_eq!(developed.file, full);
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
