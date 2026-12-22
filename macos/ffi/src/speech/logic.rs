//! The shared decisions of `lanterna_core::speech` the controller uses, under one name.

pub use lanterna_core::speech::model_policy::Gpu;
pub use lanterna_core::speech::source::{TranslateAvail, is_local_file};
pub use lanterna_core::speech::translate::TranslateFail;
