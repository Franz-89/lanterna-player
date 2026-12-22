//! The menu as plain data (so it can be tested): the entries, their order, separators and check
//! marks. The same model feeds the context menu and the menu button of the title bar; `ui/menus.rs`
//! turns it into a `GMenu`. Mirrors `windows/src/menus/menu.rs` minus what Linux does not have: "always
//! on top" (Wayland has no such request; the window menu of GNOME has it, and the app says so when
//! Picture-in-Picture starts).

use std::path::PathBuf;

use lanterna_core::media::sleep::{SleepAction, SleepSetting};
use lanterna_core::{
    MediaProfile, ModelViewState, ProjectionOverride, Repeat, StereoLayout, SubtitleSize,
};

use crate::controls::model::AbLoop;
use crate::empty_state::recent::recent_name;
use crate::i18n;
use crate::i18n::Key;
use crate::input::{self, Command, KeyScope};

mod build;
mod model;

pub(crate) use build::*;
pub(crate) use model::*;

#[cfg(test)]
mod tests;
pub(crate) mod ui;
