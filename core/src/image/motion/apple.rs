//! An iPhone's Live Photo: the clip is a `.mov` with the photo's name, and both carry the same
//! identifier (in the photo's MakerNote, in the clip's `moov/meta`).

use std::fs::File;
use std::path::{Path, PathBuf};

use super::{ImageFormat, ImageMeta, format_of_path, starts_a_movie};
use crate::common::binary::bmff::{BoxHdr, box_header, children, find_moov};
use crate::common::binary::read_at;
use crate::image::meta::{self, Budget};

const IDENTIFIER_KEY: &[u8] = b"com.apple.quicktime.content.identifier";
/// The extensions tried before the folder is read for a clip whose extension has another case.
const COMMON_EXTENSIONS: [&str; 3] = ["mov", "MOV", "Mov"];
/// Entries of a folder looked at for a clip with an unusual case.
const MAX_FOLDER_ENTRIES: usize = 20_000;
/// Most keys or items read from the movie's metadata.
const MAX_KEYS: usize = 64;

/// The `.mov` of the Live Photo at `path`, if it has an identifier and the clip beside it says the
/// same.
pub(super) fn find(path: &Path, meta: &ImageMeta) -> Option<PathBuf> {
    let id = meta.content_id.as_deref()?;
    let clip = clip_named_like(path)?;
    (identifier_of_movie(&clip).as_deref() == Some(id)).then_some(clip)
}

/// Whether the movie `clip` is the Live Photo clip of the photo `photo`: both name the same thing.
pub fn clip_belongs_to(clip: &Path, photo: &Path) -> bool {
    meta::read(photo)
        .content_id
        .is_some_and(|id| identifier_of_movie(clip).as_deref() == Some(id.as_str()))
}

/// The entries of a playlist that a movie named `clip` could be the clip of: photos of the same folder
/// with its name. Reads nothing; [`clip_belongs_to`] tells which of them it is.
pub fn photos_beside(clip: &Path, entries: &[PathBuf]) -> Vec<PathBuf> {
    let (Some(stem), Some(folder)) = (clip.file_stem(), clip.parent()) else {
        return Vec::new();
    };
    if !is_movie_name(clip) {
        return Vec::new();
    }
    entries
        .iter()
        .filter(|e| {
            e.parent() == Some(folder)
                && e.file_stem().is_some_and(|s| s.eq_ignore_ascii_case(stem))
                && can_have_clip(e)
        })
        .cloned()
        .collect()
}

/// Whether `photo` can be the still of a Live Photo, by its extension.
fn can_have_clip(photo: &Path) -> bool {
    matches!(
        format_of_path(photo),
        Some(ImageFormat::Jpeg | ImageFormat::Heif)
    )
}

/// Whether `clip` is named as a Live Photo clip: a `.mov`.
fn is_movie_name(clip: &Path) -> bool {
    clip.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mov"))
}

/// The file of the folder with the stem of `path` and the extension `mov` in any case.
fn clip_named_like(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?;
    let folder = path.parent()?;
    for extension in COMMON_EXTENSIONS {
        let clip = folder.join(stem).with_extension(extension);
        if clip.is_file() {
            return Some(clip);
        }
    }
    std::fs::read_dir(folder)
        .ok()?
        .take(MAX_FOLDER_ENTRIES)
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|other| {
            is_movie_name(other)
                && other
                    .file_stem()
                    .is_some_and(|s| s.eq_ignore_ascii_case(stem))
                && other.is_file()
        })
}

/// The identifier in the `moov/meta` of the movie `clip`, which must be a movie.
fn identifier_of_movie(clip: &Path) -> Option<String> {
    let mut file = File::open(clip).ok()?;
    let len = file.metadata().ok()?.len();
    if !starts_a_movie(&mut file, &mut Budget::new(len), 0) {
        return None;
    }
    let mut steps = 0;
    let moov = find_moov(&mut file, len, &mut steps)?;
    // An iPhone writes the metadata in `moov`, other muxers (ffmpeg) in `moov/udta`.
    let top = children(&mut file, moov.content(), moov.end(), len, &mut steps, 64);
    let udta = top
        .iter()
        .find(|b| &b.kind == b"udta")
        .map(|u| children(&mut file, u.content(), u.end(), len, &mut steps, MAX_KEYS))
        .unwrap_or_default();
    top.iter()
        .chain(&udta)
        .filter(|b| &b.kind == b"meta")
        .find_map(|meta| identifier_in_meta(&mut file, meta, len, &mut steps))
}

/// The identifier in a `meta` box of a movie.
fn identifier_in_meta(
    file: &mut File,
    meta: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<String> {
    // QuickTime writes `meta` as a plain box, ISO as a full one (four bytes of version first).
    let first = [meta.content(), meta.content() + 4]
        .into_iter()
        .find(|at| read_at(file, at + 4, 4, len).as_deref() == Some(b"hdlr"))?;
    let kids = children(file, first, meta.end(), len, steps, MAX_KEYS);
    let keys = kids.iter().find(|b| &b.kind == b"keys")?;
    let items = kids.iter().find(|b| &b.kind == b"ilst")?;
    let index = key_index(file, keys, len)?;
    let item = children(file, items.content(), items.end(), len, steps, MAX_KEYS)
        .into_iter()
        .find(|b| u32::from_be_bytes(b.kind) == index)?;
    text_of_item(file, &item, len)
}

/// The 1-based place of the identifier in the `keys` box (a version, a count, then entries of a
/// size, a namespace and a name).
fn key_index(file: &mut File, keys: &BoxHdr, len: u64) -> Option<u32> {
    let mut pos = keys.content() + 8;
    for index in 1..=MAX_KEYS as u32 {
        if pos + 8 > keys.end() {
            return None;
        }
        let head = read_at(file, pos, 8, len)?;
        let size = u64::from(u32::from_be_bytes(head[..4].try_into().ok()?));
        if size < 8 || pos + size > keys.end() {
            return None;
        }
        if size - 8 == IDENTIFIER_KEY.len() as u64
            && read_at(file, pos + 8, size - 8, len).as_deref() == Some(IDENTIFIER_KEY)
        {
            return Some(index);
        }
        pos += size;
    }
    None
}

/// The text of the `data` box of a metadata item (type and locale, then the value).
fn text_of_item(file: &mut File, item: &BoxHdr, len: u64) -> Option<String> {
    let data = box_header(file, item.content(), item.end(), len).filter(|b| &b.kind == b"data")?;
    let size = data.size.checked_sub(data.hdr + 8)?;
    if size == 0 || size > 128 || data.end() > item.end() {
        return None;
    }
    let text = read_at(file, data.content() + 8, size, len)?;
    let text = String::from_utf8(text).ok()?;
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}
