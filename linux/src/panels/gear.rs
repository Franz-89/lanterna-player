//! The gear panel: a small glass panel above the bar's gear button with the speed, the subtitles, the audio track and
//! the chapters, each on its own page. The core has its model; `draw.rs` paints it.

use lanterna_core::input::Platform;
pub use lanterna_core::menu::{GearPage, GearRowKind};
use lanterna_core::panels::gear;
pub use lanterna_core::panels::gear::{GearKey, Outcome, Part, RefreshResult, Stop};

use crate::input::text_of;
use crate::menus::MenuState;

pub(crate) mod draw;
pub(crate) mod ui;

/// The model, for the load counter of the file.
pub type GearPanel = gear::GearPanel<u64>;

/// The panel for the file whose load counter is `load`, no taller than `max_height`.
pub fn gear_panel(state: &MenuState, max_height: f32, load: u64, focus_visible: bool) -> GearPanel {
    GearPanel::new(
        Platform::Linux,
        text_of,
        state,
        max_height,
        Some(load),
        focus_visible,
    )
}
