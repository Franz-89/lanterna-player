//! The words of the photo editor that depend on a value of core: why it does not open or overwrite, what a new file
//! would lack, what went wrong. No arm stands for "the others", so a new value cannot go without a text.

use std::path::Path;

use crate::image::save::{Dropped, EditError, Refusal};
use crate::input::Texts;
use crate::panels::text::fill;

/// The name of the text that says why a picture is not edited or not overwritten.
pub const fn refusal_id(why: Refusal) -> &'static str {
    match why {
        Refusal::Animation => "edit_refusal_animation",
        Refusal::Raw => "edit_refusal_raw",
        Refusal::HdrPhoto => "edit_refusal_hdr",
        Refusal::MotionPhoto => "edit_refusal_motion",
        Refusal::LivePhoto => "edit_refusal_live_photo",
        Refusal::Format => "edit_refusal_format",
        Refusal::OtherFormat => "edit_refusal_other_format",
        Refusal::OtherPictures => "edit_refusal_other_pictures",
        Refusal::System => "edit_refusal_system",
        Refusal::Damaged => "edit_refusal_damaged",
        Refusal::NotAPicture => "edit_refusal_not_a_picture",
        Refusal::ReadOnly => "edit_refusal_read_only",
        Refusal::Original => "edit_refusal_original",
        Refusal::JpegName => "edit_refusal_jpeg_name",
        Refusal::PngName => "edit_refusal_png_name",
        Refusal::SphereView => "edit_refusal_sphere",
        Refusal::ClipPlaying => "edit_refusal_clip",
    }
}

/// The name of the text of something a new file does not have.
pub const fn dropped_id(what: Dropped) -> &'static str {
    match what {
        Dropped::ExifDamaged => "edit_loss_exif_damaged",
        Dropped::ExifTooLarge => "edit_loss_exif_too_large",
        Dropped::Xmp => "edit_loss_xmp",
        Dropped::Exif => "edit_loss_exif",
        Dropped::Regions => "edit_loss_regions",
        Dropped::OtherPictures => "edit_loss_other_pictures",
        Dropped::Iptc => "edit_loss_iptc",
        Dropped::Comments => "edit_loss_comments",
        Dropped::GainMap => "edit_loss_gain_map",
        Dropped::MotionClip => "edit_loss_motion_clip",
        Dropped::LivePhoto => "edit_loss_live_photo",
        Dropped::Transparency => "edit_loss_transparency",
    }
}

/// The name of the text of an error of the editor, whether it did not open or did not save.
pub const fn error_id(error: &EditError) -> &'static str {
    match error {
        EditError::NotEditable(why)
        | EditError::NotOverwritable(why)
        | EditError::BadTarget(why) => refusal_id(*why),
        EditError::Changed => "edit_error_changed",
        EditError::NotWritable => "edit_error_not_writable",
        EditError::Cancelled => "edit_error_cancelled",
        EditError::Failed(_) => "edit_error_failed",
    }
}

/// What a message says when the picture was saved in `file`, which lacks `dropped`. Of what a copy
/// lacks only the transparency is said, before the name: a long one is cut at the end. An app tells
/// that message as a warning.
pub fn saved_text(text: Texts, file: &Path, dropped: &[Dropped]) -> String {
    let id = if dropped.contains(&Dropped::Transparency) {
        "edit_saved_without_transparency"
    } else {
        "edit_saved"
    };
    let name = file.file_name().unwrap_or(file.as_os_str());
    fill(text, id, &[("name", &name.to_string_lossy())])
}

/// What the file would lose, a line for each; empty when it loses nothing.
pub(super) fn losses(text: Texts, dropped: &[Dropped]) -> String {
    if dropped.is_empty() {
        return String::new();
    }
    let mut lines = vec![text("edit_losses").to_owned()];
    lines.extend(
        dropped
            .iter()
            .map(|what| format!("\u{2022} {}", text(dropped_id(*what)))),
    );
    lines.join("\n")
}
