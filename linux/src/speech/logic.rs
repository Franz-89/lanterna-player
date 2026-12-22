//! The shared decisions of `lanterna_core::speech` the window code uses, under one name.

pub use lanterna_core::speech::catalog::{
    legacy_translation_bytes, legacy_translation_files, megabytes, total_bytes,
};
pub use lanterna_core::speech::model_policy::Gpu;
pub use lanterna_core::speech::run::models_busy;
pub use lanterna_core::speech::source::{
    TranslateAvail, audio_stream_index, follows_audio, generated_source, has_audio, is_image_codec,
    is_local_file, shows_cached, translate_avail, translation_target,
};
pub use lanterna_core::speech::translate::TranslateFail;
