//! The menus of the player as data: what they list, in which order, what is on, checked or greyed, and the keys
//! beside the entries. The context menu ([`context_menu`]), its parts for a menu bar, the list of TVs
//! ([`cast_menu`]) and the pages of the gear panel ([`gear_page`]) are built from one [`MenuState`]; the apps draw
//! them with the menus of their system and run the [`Action`] of the entry the user picks.
//!
//! The rules that turn an entry off depend only on the [`MenuFacts`] ([`MenuFacts::availability`]), so a menu bar
//! that keeps its own layout asks them without building the lists.

mod build;
mod gear;
mod model;
mod rules;
mod speech;
mod text;
mod tracks;

pub use build::{MenuPart, cast_menu, context_menu, menu_part, spoken_language_menu};
pub use gear::{
    GearDeps, GearPage, GearRow, GearRowKey, GearRowKind, gear_page, gear_page_applies,
};
pub use model::*;
pub use rules::{Availability, MenuFacts};
pub use speech::transcript_language_menu;
pub use text::{ab_menu_id, sleep_menu_title, sleep_state, text_ids};

#[cfg(test)]
mod tests;
