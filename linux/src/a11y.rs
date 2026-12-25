//! Accessibility of the drawn controls: what the bar, the orientation sphere and the side panels look like to
//! a screen reader (AT-SPI, through GTK). The names, roles and values are the ones the Windows app
//! gives UI Automation (`windows/src/a11y/bridge.rs`).
//!
//! The controls are painted by the layer, so GTK knows nothing about them. Each one is exposed as a
//! small object implementing `GtkAccessible` (GTK >= 4.10 allows non-widget accessibles), a child
//! of the layer in the accessibility tree. `describe` turns the layer's model into a flat list of
//! `Spec`s (pure, tested); `Tree` keeps one object per spec and pushes only what changed.
//!
//! Nothing is built until assistive technology asks for the layer's children or the keyboard moves
//! the focus ring (see `Layer::start_a11y`), so a session without a screen reader pays nothing.
//!
//! GTK only offers AT-SPI actions ("click") to widgets, not to these objects. The layer itself is a
//! widget with an `activate` action that presses the control that has the focus (see
//! `Layer::connect_a11y_activate`), and a screen reader user also activates it with Space or Enter,
//! as on the keyboard. Switches, radio buttons and playlist rows tell their state (checked,
//! selected). Values can be set: the seek and volume sliders implement `GtkAccessibleRange`.
//! Messages are spoken with `announce` (see `announce.rs`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use crate::controls::layer::Model;
use crate::controls::layout;
use crate::controls::layout::{Rect, WidgetId};
use crate::controls::model::{Kind, Widget};
use crate::i18n;
use crate::panels::about::AboutPanel;
use crate::panels::about::Part as AboutPart;
use crate::panels::convert::{BlockId, Part as ConvertPart};
use crate::panels::gear::{GearPanel, Stop as GearStop};
use crate::panels::panel::Panel;
use crate::panels::playlist::{Part as PlaylistPart, PlaylistPanel};
use crate::panels::settings::{Control, RowId, SettingsPanel, Stop};
use crate::panels::shortcuts::ShortcutsPanel;
use crate::platform::util::fmt_time;
use crate::view360::orient_sphere;
use lanterna_core::panels::photo_edit::PartId;

mod announce;
mod convert;
mod edit;
mod nodes;
mod spec;
mod tree;
mod value;

pub(crate) use announce::*;
pub(crate) use nodes::*;
pub(crate) use spec::*;
pub(crate) use tree::*;

#[cfg(test)]
mod tests;
