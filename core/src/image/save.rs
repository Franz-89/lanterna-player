//! Saving an edited picture: the picture at full resolution through the colour chain, written as a
//! new file beside the original or in its place.
//!
//! - JPEG in, JPEG out; HEIC and camera files give a JPEG, but a HEIC with transparency a PNG;
//!   every other format gives a PNG. The alpha plane of a HEIC or AVIF is turned and cropped with
//!   the colour and otherwise kept as it is.
//! - The shooting data stay: the EXIF block (orientation 1, new size, no thumbnail; for camera files,
//!   TIFF, JPEG XL, JPEG 2000 and JPEG XR a block built from the camera, moment, exposure and GPS
//!   tags of the file), the ICC profile, the XMP packet (orientation and sizes new, develop settings
//!   out), the IPTC data and comments of a JPEG, the texts and physical size of a PNG. What would
//!   be false in the new file goes: gain map, picture index, motion and Live Photo markers, and any
//!   XMP that speaks of them. GPS stays, the photo is the user's own. What is not kept is in
//!   [`Saved::dropped`].
//! - A copy is `<stem>-edited.<ext>` beside the original, then `-edited-2`...; an existing file is
//!   never replaced. Overwriting is the checked copy of the rotation code, and only where
//!   [`can_overwrite`] says so.
//! - A copy can also go to a file the user chose ([`Mode::Chosen`]), for a picture whose folder
//!   cannot be written: never the original, and only under a name that says the format.
//! - On a cancel or an error no partial or temporary file stays.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::common::util::{folder, is_writable};
use crate::engine::mpv::MpvLib;
use crate::image::edit::{Adjustments, Chain, ColorSpace, PixelBuf};
use crate::image::format::ImageFormat;
use crate::image::hdr::{find_gain_map_in, has_other_pictures_in};
use crate::image::meta::Exif;
use crate::image::motion::{MotionSource, find_motion_in};
use png::text_metadata::ITXtChunk;

mod alpha;
mod error;
mod exif;
mod extras;
mod integrity;
mod jpeg_in;
mod jpeg_out;
pub(super) mod orient;
mod photoshop;
pub(super) mod png_in;
mod png_out;
mod policy;
mod profile;
mod source;
mod target;
mod xmp;

pub(in crate::image) use exif::MAX_JPEG_EXIF;
pub(crate) use extras::Extras;
#[cfg(test)]
pub(in crate::image) use integrity::is_complete;
pub(in crate::image) use integrity::{Ended, GIF_END, PNG_END};
pub(in crate::image) use jpeg_in::{Headers as JpegHeaders, tolerant_headers as jpeg_headers};
pub(in crate::image) use orient::turn_here;
pub(in crate::image) use png_in::has_other_colours;
pub(in crate::image) use policy::Facts;
pub(crate) use profile::Profile;
#[cfg(test)]
pub(in crate::image) use profile::display_p3_icc;
pub(in crate::image) use profile::for_jpeg as icc_of;
pub(in crate::image) use profile::{Followed, follow};
pub(in crate::image) use source::{
    Env, Source, light_exif, read as read_source_file, read_still_webp,
};

#[cfg(test)]
mod tests;

pub use error::EditError;
pub use policy::{OutputFormat, Refusal, can_edit, can_overwrite};

pub use crate::image::rotate_file::FileIdentity;

pub(in crate::image) use jpeg_out::{MAX_XMP, Metadata, insert_segments, round_to_eight};
use jpeg_out::{QUALITY, encode_jpeg};
use target::{Temporary, free_copy_name, is_same_picture, publish_at, publish_copy, publish_over};

/// Where the edited picture goes.
#[derive(Clone, Copy, Debug)]
pub enum Mode<'a> {
    /// A new file beside the original.
    Copy,
    /// The place of the original, which must still be the file `expected` describes.
    Overwrite { expected: FileIdentity },
    /// A copy in the file the user chose, which replaces what has that name.
    Chosen { target: &'a Path },
}

/// What to save.
pub struct SaveRequest<'a> {
    /// The picture to edit.
    pub source: &'a Path,
    /// Where its original pixels and metadata are read from when `source` was overwritten already.
    pub original: Option<&'a Path>,
    pub adjustments: &'a Adjustments,
    pub mode: Mode<'a>,
    /// A folder for what converted formats and libmpv need while the picture is read.
    pub cache_dir: &'a Path,
    /// The libmpv that decodes the formats core cannot (WebP, AVIF, HEIC, TIFF, BMP...); without
    /// one those pictures cannot be edited.
    pub mpv: Option<&'a Arc<MpvLib>>,
}

/// Something of the original that the saved file does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The EXIF block is damaged.
    ExifDamaged,
    /// The EXIF block does not fit the segment of a JPEG.
    ExifTooLarge,
    /// The XMP packet (keywords, ratings, captions): it could not be carried over with certainty,
    /// or it speaks of parts the new file does not have.
    Xmp,
    /// The shooting data (camera, date, exposure, GPS) of a camera file or other format whose
    /// EXIF could not be copied, or a text of the user (comment, description, artist, copyright)
    /// that the small block built for these formats does not hold. Maker notes and technical
    /// fields that block leaves out by design are not reported.
    Exif,
    /// The places of faces, regions and the panorama description in the XMP, which say where
    /// things were in pixels the new picture no longer has.
    Regions,
    /// Other pictures inside the file: a depth map, another view, an auxiliary picture of a HEIF
    /// or AVIF file.
    OtherPictures,
    /// IPTC data (captions, keywords) or other Photoshop resources of a JPEG.
    Iptc,
    /// Comments of a JPEG or text chunks of a PNG.
    Comments,
    /// The gain map of an HDR photo.
    GainMap,
    /// The clip inside a motion photo.
    MotionClip,
    /// The tie to the clip of a Live Photo, which stays with the original.
    LivePhoto,
    /// The alpha plane of a HEIC or AVIF, which cannot be read.
    Transparency,
}

/// A saved picture.
#[derive(Clone, Debug)]
pub struct Saved {
    /// The file written.
    pub path: PathBuf,
    pub format: OutputFormat,
    /// Width and height of the picture.
    pub size: (u32, u32),
    /// Bytes in the file.
    pub bytes: u64,
    pub dropped: Vec<Dropped>,
    /// The file as it is now.
    pub identity: FileIdentity,
}

/// What the editor may do with a file, from one look at it.
pub(crate) struct Verdict {
    pub(crate) edit: Result<(), Refusal>,
    pub(crate) overwrite: Result<(), Refusal>,
}

/// [`can_edit`] and [`can_overwrite`] together.
pub(crate) fn verdict(path: &Path) -> Verdict {
    match Facts::read(path) {
        Some(facts) => Verdict {
            edit: facts.editable(path),
            overwrite: facts.overwritable(path),
        },
        None => Verdict {
            edit: Err(Refusal::NotAPicture),
            overwrite: Err(Refusal::NotAPicture),
        },
    }
}

/// The upright picture at `path` with its colour space, as a save reads it.
pub(crate) fn read_picture(
    path: &Path,
    cache_dir: &Path,
    mpv: Option<&Arc<MpvLib>>,
    cancel: &AtomicBool,
) -> Result<(PixelBuf, ColorSpace), EditError> {
    let source = read_source(path, cache_dir, mpv, cancel)?;
    Ok((source.pixels, source.space))
}

fn read_source(
    path: &Path,
    cache_dir: &Path,
    mpv: Option<&Arc<MpvLib>>,
    cancel: &AtomicBool,
) -> Result<Source, EditError> {
    let facts = Facts::read(path).ok_or(EditError::NotEditable(Refusal::NotAPicture))?;
    facts.editable(path).map_err(EditError::NotEditable)?;
    let env = Env {
        cache_dir,
        mpv,
        cancel,
        kept: None,
        whole: false,
        converting: false,
    };
    Ok(read_source_file(path, &facts, &env)?)
}

/// Writes the picture at `original` with `adjustments` to the PNG file `to` (a screenshot of the
/// editor): the pixels and the colour profile, nothing else of the file.
pub(crate) fn write_png(
    original: &Path,
    adjustments: &Adjustments,
    cache_dir: &Path,
    mpv: Option<&Arc<MpvLib>>,
    to: &Path,
) -> Result<(), EditError> {
    let cancel = AtomicBool::new(false);
    let source = read_source(original, cache_dir, mpv, &cancel)?;
    let size = (source.pixels.width(), source.pixels.height());
    let edited = Chain::new(adjustments, &source.space, size).render(&source.pixels, &cancel)?;
    let chunks = Extras::default().png;
    Ok(png_out::encode_png(
        &edited,
        &source.profile,
        None,
        chunks,
        to,
    )?)
}

/// What is known about the file at `path`, for the tests that time the steps.
#[cfg(test)]
fn policy_facts(path: &Path) -> policy::Facts {
    Facts::read(path).expect("a picture")
}

/// What of the original does not come along, from what the file holds.
fn lost(path: &Path, facts: &Facts) -> Vec<Dropped> {
    let mut lost = Vec::new();
    // By what the file is, whatever its name says.
    let format = facts.sniffed.format;
    let gain_map = find_gain_map_in(path, format, &facts.meta).is_some();
    if gain_map {
        lost.push(Dropped::GainMap);
    }
    match find_motion_in(path, format, &facts.meta) {
        Some(MotionSource::Embedded { .. }) => lost.push(Dropped::MotionClip),
        Some(MotionSource::Sidecar(_)) => lost.push(Dropped::LivePhoto),
        None => {}
    }
    if has_other_pictures_in(path, format, &facts.meta)
        || source::containers::has_auxiliary_picture(path, format, gain_map)
    {
        lost.push(Dropped::OtherPictures);
    }
    lost
}

/// What a save dialog offers for a copy of a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyProposal {
    /// The folder of the picture, where the dialog starts; `None` when what is put beside the
    /// picture does not stay there, so that the folder is not a place to offer.
    pub folder: Option<PathBuf>,
    /// The name the copy would get there, `<stem>-edited.<ext>`.
    pub name: OsString,
    pub format: OutputFormat,
}

/// What to ask when a copy of the picture at `path` cannot be written beside it; `None` when it
/// can, or when the file is no picture. `stays_beside` is false for a path whose folder is only a
/// view of one file, where a new file would be written and never reach the user.
pub fn copy_proposal(path: &Path, stays_beside: bool) -> Option<CopyProposal> {
    if stays_beside && is_writable(folder(path)) {
        return None;
    }
    let format = Facts::read(path)?.output_format(path);
    Some(CopyProposal {
        folder: stays_beside.then(|| folder(path).to_path_buf()),
        name: free_copy_name(path, &policy::copy_extension(path, format)),
        format,
    })
}

/// Whether the file the user chose can take a copy of `source` in `format`.
fn check_chosen(target: &Path, source: &Path, format: OutputFormat) -> Result<(), EditError> {
    if is_same_picture(target, source) {
        return Err(EditError::BadTarget(Refusal::Original));
    }
    // The format is the one of the picture, never that of the name. The name cannot be mended
    // here: a path of the document portal can only be written under the name the dialog gave.
    if !format.names(target) {
        return Err(EditError::BadTarget(match format {
            OutputFormat::Jpeg => Refusal::JpegName,
            OutputFormat::Png => Refusal::PngName,
        }));
    }
    if std::fs::metadata(target).is_ok_and(|m| m.permissions().readonly()) {
        return Err(EditError::NotWritable);
    }
    Ok(())
}

/// Where the finished file goes.
enum Publish<'a> {
    Beside,
    Over(PathBuf, FileIdentity),
    At(&'a Path),
}

/// Saves the picture of `request`. Stops with [`EditError::Cancelled`] soon after `cancel` is set.
pub fn save(request: &SaveRequest, cancel: &AtomicBool) -> Result<Saved, EditError> {
    let path = request.source;
    let original = request.original.unwrap_or(path);
    let running = || {
        if cancel.load(Ordering::Relaxed) {
            Err(EditError::Cancelled)
        } else {
            Ok(())
        }
    };
    running()?;
    let facts = Facts::read(original).ok_or(EditError::NotEditable(Refusal::NotAPicture))?;
    facts.editable(original).map_err(EditError::NotEditable)?;
    let format = facts.output_format(original);
    let (publish, temporary) = match request.mode {
        Mode::Copy => (Publish::Beside, Temporary::create(path)?),
        Mode::Chosen { target } => {
            check_chosen(target, path, format)?;
            (Publish::At(target), Temporary::create(target)?)
        }
        Mode::Overwrite { expected } => {
            facts
                .overwritable(path)
                .map_err(EditError::NotOverwritable)?;
            let real = std::fs::canonicalize(path)?;
            let meta = std::fs::metadata(&real)?;
            if FileIdentity::from(&meta) != expected {
                return Err(EditError::Changed);
            }
            if meta.permissions().readonly() {
                return Err(EditError::NotWritable);
            }
            let temporary = Temporary::create(&real)?;
            (Publish::Over(real, expected), temporary)
        }
    };
    let env = Env {
        cache_dir: request.cache_dir,
        mpv: request.mpv,
        cancel,
        kept: None,
        whole: false,
        converting: false,
    };
    let Source {
        pixels,
        space,
        profile,
        exif,
        extras,
        text_lost,
        followed: _,
        profile_lost: _,
    } = read_source_file(original, &facts, &env)?;
    running()?;
    let chain = Chain::new(
        request.adjustments,
        &space,
        (pixels.width(), pixels.height()),
    );
    let edited = chain.render(&pixels, cancel)?;
    drop(pixels);
    running()?;
    let size = (edited.width(), edited.height());
    let same_geometry = keeps_geometry(request.adjustments, &facts);
    let mut found = Found {
        exif,
        lost: extras.lost.clone(),
    };
    found.lost.extend(text_lost);
    let Carried { dropped, exif, xmp } =
        carry(original, &facts, format, (size, same_geometry), found);
    let parts = Parts {
        profile: &profile,
        exif,
        xmp,
        extras,
    };
    write(&edited, format, parts, temporary.path())?;
    running()?;
    let (path, identity) = match publish {
        Publish::Beside => {
            let named = publish_copy(temporary, path, &policy::copy_extension(path, format))?;
            let identity = FileIdentity::of(&named)?;
            (named, identity)
        }
        Publish::At(target) => {
            publish_at(temporary, target)?;
            (target.to_path_buf(), FileIdentity::of(target)?)
        }
        Publish::Over(real, expected) => {
            let identity = publish_over(temporary, &real, expected)?;
            (real, identity)
        }
    };
    Ok(Saved {
        bytes: std::fs::metadata(&path)?.len(),
        path,
        format,
        size,
        dropped,
        identity,
    })
}

/// Whether the new picture has the geometry of the old one: nothing turned, mirrored, straightened
/// or cropped, and the file did not hold the picture turned by its orientation.
fn keeps_geometry(adjustments: &Adjustments, facts: &Facts) -> bool {
    !adjustments.clamped().moves_pixels() && facts.sniffed.orientation == 1
}

/// What the file holds besides the picture that goes into the new one.
pub(in crate::image) struct Found {
    /// The TIFF payload of the EXIF block.
    pub(in crate::image) exif: Option<Vec<u8>>,
    /// What the readers of the file already know is left out.
    pub(in crate::image) lost: Vec<Dropped>,
}

/// What goes into the new file besides the picture, and what does not.
pub(in crate::image) struct Carried {
    pub(in crate::image) dropped: Vec<Dropped>,
    pub(in crate::image) exif: Option<Vec<u8>>,
    pub(in crate::image) xmp: Option<String>,
}

/// The one place that decides what of the original the new file lacks, for a save and for the
/// question before it. `(size, same_geometry)` are the size of the new picture and whether it
/// has the geometry of the old one.
pub(in crate::image) fn carry(
    path: &Path,
    facts: &Facts,
    format: OutputFormat,
    (size, same_geometry): ((u32, u32), bool),
    found: Found,
) -> Carried {
    let mut dropped = lost(path, facts);
    found.lost.iter().for_each(|d| note(&mut dropped, *d));
    let exif = found.exif.and_then(|block| {
        let made = if same_geometry {
            exif::for_same_geometry(&block, size)
        } else {
            exif::for_new_picture(&block, size)
        };
        match made {
            Ok(block) => Some(block),
            Err(_) => {
                note(&mut dropped, Dropped::ExifDamaged);
                None
            }
        }
    });
    let exif = exif.filter(|block| {
        let fits = format != OutputFormat::Jpeg || block.len() <= exif::MAX_JPEG_EXIF;
        if !fits {
            note(&mut dropped, Dropped::ExifTooLarge);
        }
        fits
    });
    if exif.is_none()
        && !dropped.contains(&Dropped::ExifDamaged)
        && !dropped.contains(&Dropped::ExifTooLarge)
        && facts.meta.exif != Exif::default()
    {
        note(&mut dropped, Dropped::Exif);
    }
    let xmp = match facts.meta.xmp.as_slice() {
        [] => None,
        [packet] => {
            let made = if same_geometry {
                xmp::for_same_geometry(packet, size)
            } else {
                xmp::for_new_picture(packet, size)
            };
            if made.is_ok() && !same_geometry && xmp::has_places(packet) {
                note(&mut dropped, Dropped::Regions);
            }
            made.ok()
        }
        _ => None,
    };
    let xmp = xmp.filter(|packet| {
        let fits = format != OutputFormat::Jpeg || packet.len() <= MAX_XMP;
        if !fits {
            note(&mut dropped, Dropped::Xmp);
        }
        fits
    });
    if xmp.is_none() && !facts.meta.xmp.is_empty() {
        note(&mut dropped, Dropped::Xmp);
    }
    Carried { dropped, exif, xmp }
}

/// Brings what the metadata of `carried` says in pixels from a picture of `from` to the same
/// picture made `to`: the subject, the resolution of the sensor, the panorama and the size face
/// regions were marked on. What cannot be brought is taken out, and told where it is a region. A
/// picture that was not `upright` in its file has lost its places already, but for the subject in
/// the XMP, which goes.
pub(in crate::image) fn rescale(
    carried: &mut Carried,
    from: (u32, u32),
    to: (u32, u32),
    upright: bool,
) {
    if let Some(block) = &mut carried.exif {
        exif::scale_places(block, from, to);
    }
    if let Some(packet) = carried.xmp.take() {
        let made = if upright {
            xmp::scaled(&packet, from, to)
        } else {
            xmp::without_subject(&packet).map(|packet| (packet, false))
        };
        match made {
            Ok((packet, left_out)) => {
                if left_out {
                    note(&mut carried.dropped, Dropped::Regions);
                }
                carried.xmp = Some(packet);
            }
            Err(_) => note(&mut carried.dropped, Dropped::Xmp),
        }
    }
}

/// What the picture at `path` will lack when it is saved with `adjustments`, from what the file
/// says before the picture is decoded: the same decisions as [`Saved::dropped`], so that an app can
/// warn before it replaces a file. Texts of a PNG that do not fit the budget, and what only a
/// converter's output shows (a camera file's preview), are known only after the save.
pub fn will_lack(path: &Path, adjustments: &Adjustments) -> Result<Vec<Dropped>, EditError> {
    let facts = Facts::read(path).ok_or(EditError::NotEditable(Refusal::NotAPicture))?;
    facts.editable(path).map_err(EditError::NotEditable)?;
    let format = facts.output_format(path);
    let source = facts.meta.size.unwrap_or((1, 1));
    let size = crate::image::edit::output_size(adjustments, source.0, source.1);
    let (exif, mut lost) = light_exif(path, &facts);
    if facts.sniffed.format == ImageFormat::Jpeg {
        lost.extend(source::light_extras(path));
    }
    if alpha::plane(path, facts.sniffed.format).is_some_and(|plane| plane.moving) {
        lost.push(Dropped::Transparency);
    }
    let found = Found { exif, lost };
    let same_geometry = keeps_geometry(adjustments, &facts);
    Ok(carry(path, &facts, format, (size, same_geometry), found).dropped)
}

/// Notes that `what` is not in the new file, once.
fn note(dropped: &mut Vec<Dropped>, what: Dropped) {
    if !dropped.contains(&what) {
        dropped.push(what);
    }
}

/// What goes into the new file besides the picture.
struct Parts<'a> {
    profile: &'a Profile,
    exif: Option<Vec<u8>>,
    xmp: Option<String>,
    extras: Extras,
}

/// Encodes `pixels` into the file `to`.
fn write(
    pixels: &PixelBuf,
    format: OutputFormat,
    parts: Parts,
    to: &Path,
) -> Result<(), EditError> {
    let Parts {
        profile,
        exif,
        xmp,
        extras,
    } = parts;
    match format {
        OutputFormat::Png => {
            let mut chunks = extras.png;
            if let Some(packet) = xmp {
                chunks
                    .international
                    .push(ITXtChunk::new("XML:com.adobe.xmp", packet));
            }
            png_out::encode_png(pixels, profile, exif.as_deref(), chunks, to)?;
            // The file is on the disk before it takes the place of anything.
            Ok(std::fs::OpenOptions::new()
                .write(true)
                .open(to)?
                .sync_all()?)
        }
        OutputFormat::Jpeg => {
            let icc = profile::for_jpeg(profile);
            let bytes = encode_jpeg(
                pixels,
                QUALITY,
                Metadata {
                    exif: exif.as_deref(),
                    icc: icc.as_deref(),
                    xmp: xmp.as_deref().map(str::as_bytes),
                    iptc: extras.iptc.as_deref(),
                    comments: &extras.comments,
                },
            )?;
            write_file(to, &bytes)
        }
    }
}

/// `bytes` as the whole content of the file `to`, which exists and is ours.
fn write_file(to: &Path, bytes: &[u8]) -> Result<(), EditError> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(to)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
