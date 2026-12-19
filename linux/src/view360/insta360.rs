//! What to tell about an Insta360 file that just loaded.

use crate::i18n::Key;

/// What to tell about an Insta360 file that just loaded: it plays as its low-resolution preview,
/// or the other file of its pair is missing or cannot be used (named in the text).
pub(crate) fn insta360_notice(info: &lanterna_core::MediaInfo) -> Option<(Key, Option<String>)> {
    if info.insta360_preview {
        return Some((Key::OsdInsta360Preview, None));
    }
    if !info.insta360_missing_twin {
        return info
            .insta360_missing_lens
            .then_some((Key::OsdInsta360MissingLens, None));
    }
    let twin = lanterna_core::video360::insta360::twin_of(std::path::Path::new(&info.path))?;
    let name = twin.file_name()?.to_string_lossy().into_owned();
    Some((Key::OsdInsta360MissingTwin, Some(name)))
}

#[cfg(test)]
mod tests;
