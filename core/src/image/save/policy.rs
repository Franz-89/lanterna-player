//! What may be done with a file: which format a saved picture has, and when the original may be
//! replaced. One place, so that the apps explain a refusal with the reason it carries.

use std::path::Path;

use super::alpha;
use super::integrity;
use crate::common::util::{folder, is_writable};
use crate::image::format::ImageFormat;
use crate::image::hdr::{find_gain_map, has_other_pictures};
use crate::image::meta::{self, ImageMeta};
use crate::image::motion::{MotionSource, find_motion};
use crate::image::sniff::{Sniffed, sniff};

/// The format a saved picture is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Jpeg,
    Png,
}

impl OutputFormat {
    /// The format a picture of `source` is saved in: JPEG, HEIC and camera files give a JPEG,
    /// everything else a PNG.
    pub const fn of(source: ImageFormat) -> Self {
        match source {
            ImageFormat::Jpeg | ImageFormat::Heif | ImageFormat::Raw => Self::Jpeg,
            _ => Self::Png,
        }
    }

    /// The extensions a file of this format may be named with.
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Jpeg => &JPEG_EXTENSIONS,
            Self::Png => &["png"],
        }
    }

    /// Whether the name of `path` says this format.
    pub(super) fn names(self, path: &Path) -> bool {
        has_extension(path, self.extensions())
    }

    /// The extension a new file of this format gets.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }
}

/// Why a picture is not edited, or not saved over its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// An animation has no single picture to edit.
    #[error("an animation cannot be edited")]
    Animation,
    /// The file is a camera file, which stays as the camera wrote it.
    #[error("a camera file is never overwritten")]
    Raw,
    /// The file holds a gain map, which an edited picture would no longer match.
    #[error("a photo with a gain map (HDR) is never overwritten")]
    HdrPhoto,
    /// The file holds a short clip that an edited picture would lose.
    #[error("a motion photo is never overwritten")]
    MotionPhoto,
    /// The photo is the still of a Live Photo, whose clip lives in a file of its own.
    #[error("a Live Photo is never overwritten")]
    LivePhoto,
    /// The format holds light the editor cannot follow (floating point, HDR, film scans).
    #[error("this format cannot be edited")]
    Format,
    /// The saved picture would be in another format than the file, or not in the file's own kind of
    /// container.
    #[error("only a JPEG or PNG file is overwritten, in the same format")]
    OtherFormat,
    /// The file holds other pictures (a depth map, another view) that an edited picture would lose.
    #[error("a photo with other pictures inside is never overwritten")]
    OtherPictures,
    /// This system cannot decode the format.
    #[error("this system cannot open this format")]
    System,
    /// The file is cut short or damaged: what could be read is saved as a copy, never over it.
    #[error("a damaged file is never overwritten")]
    Damaged,
    /// The file or its folder cannot be written.
    #[error("the file or its folder is read-only")]
    ReadOnly,
    /// The file chosen for a copy is the original.
    #[error("the original is not replaced by a copy")]
    Original,
    /// A copy saved as JPEG was given a name of something else.
    #[error("the name of a JPEG must end in .jpg")]
    JpegName,
    /// A copy saved as PNG was given a name of something else.
    #[error("the name of a PNG must end in .png")]
    PngName,
    /// The file is no picture.
    #[error("the file is not a picture")]
    NotAPicture,
    /// The picture is shown as a 360 view, which has no frame to edit.
    #[error("a picture shown as a 360 view cannot be edited")]
    SphereView,
    /// The clip of the motion photo plays in place of the picture.
    #[error("the picture cannot be edited while its clip plays")]
    ClipPlaying,
}

/// The extensions of a JPEG file that is saved over as a JPEG.
const JPEG_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "jpe", "jfif"];

/// Whether `path` has one of `extensions`.
fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The extension of the copy of `path` that is saved as `format`: a JPEG keeps `jpeg`, `jpe` or
/// `jfif`, and a PNG its own.
pub(super) fn copy_extension(path: &Path, format: OutputFormat) -> String {
    let own = path.extension().and_then(|e| e.to_str());
    match (format, own) {
        (OutputFormat::Jpeg, Some(e)) if has_extension(path, &JPEG_EXTENSIONS) => e.to_owned(),
        _ => format.extension().to_owned(),
    }
}

/// Whether a system, Windows or not, can decode `format`: JPEG XR goes through the Windows imaging
/// component.
pub(super) fn decodable_here(format: ImageFormat, windows: bool) -> bool {
    windows || format != ImageFormat::JpegXr
}

/// What is known about a file before anything is decoded.
pub(in crate::image) struct Facts {
    pub(in crate::image) sniffed: Sniffed,
    pub(in crate::image) meta: ImageMeta,
}

impl Facts {
    /// Reads the content of `path`; `None` when it is no picture.
    pub(in crate::image) fn read(path: &Path) -> Option<Self> {
        let sniffed = sniff(path)?;
        let meta = meta::read(path);
        Some(Self { sniffed, meta })
    }

    /// The format an edited picture of this file is saved in: that of [`OutputFormat::of`], but a
    /// PNG for a HEIC whose transparency can be read.
    pub(super) fn output_format(&self, path: &Path) -> OutputFormat {
        let format = self.sniffed.format;
        let transparent = format == ImageFormat::Heif
            && alpha::plane(path, format).is_some_and(|plane| !plane.moving);
        if transparent {
            OutputFormat::Png
        } else {
            OutputFormat::of(format)
        }
    }

    /// Whether the picture can be edited at all.
    pub(super) fn editable(&self, path: &Path) -> Result<(), Refusal> {
        if self.sniffed.animated {
            return Err(Refusal::Animation);
        }
        self.decodable(path)
    }

    /// Whether this system can read the picture, or the first one of an animation, as colours a
    /// photo can hold.
    pub(in crate::image) fn decodable(&self, path: &Path) -> Result<(), Refusal> {
        if !decodable_here(self.sniffed.format, cfg!(windows)) {
            return Err(Refusal::System);
        }
        let float_pnm =
            self.sniffed.format == ImageFormat::Pnm && has_extension(path, &["pfm", "phm"]);
        if float_pnm
            || matches!(
                self.sniffed.format,
                ImageFormat::Exr | ImageFormat::Hdr | ImageFormat::Dpx
            )
        {
            return Err(Refusal::Format);
        }
        Ok(())
    }

    /// Whether the file may be replaced by the edited picture.
    pub(super) fn overwritable(&self, path: &Path) -> Result<(), Refusal> {
        self.editable(path)?;
        let format = self.sniffed.format;
        if format == ImageFormat::Raw {
            return Err(Refusal::Raw);
        }
        // A HEIC is never overwritten whatever it holds: the reason given for it is its format.
        if format != ImageFormat::Heif && find_gain_map(path, &self.meta).is_some() {
            return Err(Refusal::HdrPhoto);
        }
        match find_motion(path, &self.meta) {
            Some(MotionSource::Embedded { .. }) => return Err(Refusal::MotionPhoto),
            Some(MotionSource::Sidecar(_)) => return Err(Refusal::LivePhoto),
            None => {}
        }
        if has_other_pictures(path, &self.meta) {
            return Err(Refusal::OtherPictures);
        }
        let same_container = match format {
            ImageFormat::Jpeg => has_extension(path, &JPEG_EXTENSIONS),
            ImageFormat::Png => has_extension(path, &["png"]),
            _ => false,
        };
        if !same_container {
            return Err(Refusal::OtherFormat);
        }
        if !integrity::is_complete(path, format) {
            return Err(Refusal::Damaged);
        }
        // Last, so that a reason which holds in any folder is the one that is told. A link is
        // followed: the file that would be replaced is the one it leads to.
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if is_writable(&real) && is_writable(folder(&real)) {
            Ok(())
        } else {
            Err(Refusal::ReadOnly)
        }
    }
}

/// Whether the picture at `path` may be saved over its own file, or why not. Reads the content of
/// the file: a camera file, a photo with a gain map, a motion photo, a Live Photo, an animation
/// and a file whose saved picture would be in another format and a damaged file are refused.
pub fn can_overwrite(path: &Path) -> Result<(), Refusal> {
    match Facts::read(path) {
        Some(facts) => facts.overwritable(path),
        None => Err(Refusal::NotAPicture),
    }
}

/// Whether the picture at `path` can be edited and saved as a copy, or why not.
pub fn can_edit(path: &Path) -> Result<(), Refusal> {
    match Facts::read(path) {
        Some(facts) => facts.editable(path),
        None => Err(Refusal::NotAPicture),
    }
}
