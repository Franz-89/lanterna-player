//! The panels that list rows (settings, statistics, picture information, phone remote) for the Mac app: the panel of
//! the core (`lanterna_core::panels::settings::SettingsPanel`) as one object.
//!
//! [`PanelBridge`] is used on the main thread: Swift forwards the input, then paints what [`PanelBridge::scene`] says.
//! The scene is read after an input or after new rows were pushed, never per frame. The only call out is
//! [`PanelHost::note_height`], made inside the constructors and the `set_*` calls that bring new texts.

mod scene;

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::cast::http::remote::qr;
use lc::panels::image_info::image_info_rows;
use lc::panels::remote::remote_rows;
use lc::panels::settings::{
    NoteSetting, Outcome, PanelKind, PanelTexts, Row, RowId, SettingsPanel,
};
use lc::panels::statistics::statistics_report;
use lc::panels::{PanelKey, Scroll};

use crate::address::InfoRow;
use crate::panel_rows::{StatisticsReading, settings_core_rows};
use crate::phone_remote::PhoneQr;
use crate::settings::Settings;
use crate::speech_ctl::HardwareState;
use crate::strings::by_id;
use crate::sync::lock_unpoisoned;

pub use scene::*;

/// What the app gives the panels. Implemented in Swift. It may not call a panel back before it returns: the panel is
/// locked while it measures.
#[uniffi::export(with_foreign)]
pub trait PanelHost: Send + Sync {
    /// The height of `text` in the small font of the panels, wrapped to `width`, in points.
    fn note_height(&self, text: String, width: f64) -> f64;
}

/// A key the panel takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PanelKeyInput {
    Left,
    Right,
    Up,
    Down,
    Tab {
        backwards: bool,
    },
    /// Return or Space.
    Activate,
    PageUp,
    PageDown,
    Home,
    End,
}

/// What an input of the user comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PanelOutcome {
    None,
    Close,
    /// The user changed the value of a row, or pressed its button: `index` is the option chosen.
    Changed {
        row: RowId,
        index: u32,
    },
}

impl From<Outcome> for PanelOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::None => Self::None,
            Outcome::Close => Self::Close,
            Outcome::Changed(change) => Self::Changed {
                row: change.row,
                index: change.index as u32,
            },
        }
    }
}

/// The panel holds the two `Rc`s that measure its texts.
struct Owned(SettingsPanel);

// SAFETY: the `Rc`s are made in `PanelBridge::make` for this panel alone and no clone of them leaves it; what they
// capture is `Send`. The panel is only used under the mutex of `PanelBridge`, so they move between threads as a whole
// with their only owner.
unsafe impl Send for Owned {}

/// The matrix of a QR code of the phone remote, `None` when it is not the size the core makes.
fn matrix(qr: Option<PhoneQr>) -> Option<Box<qr::Matrix>> {
    let qr =
        qr.filter(|q| q.size as usize == qr::SIZE && q.modules.len() == qr::SIZE * qr::SIZE)?;
    let mut matrix = Box::new([[false; qr::SIZE]; qr::SIZE]);
    for (i, dark) in qr.modules.into_iter().enumerate() {
        matrix[i / qr::SIZE][i % qr::SIZE] = dark;
    }
    Some(matrix)
}

/// An open panel of rows.
#[derive(uniffi::Object)]
pub struct PanelBridge {
    panel: Mutex<Owned>,
}

impl PanelBridge {
    fn make(
        kind: PanelKind,
        rows: Vec<Row>,
        height: f64,
        host: Arc<dyn PanelHost>,
    ) -> SettingsPanel {
        let texts = PanelTexts {
            text: by_id,
            note_height: Rc::new(move |text: &str, width: f32| {
                host.note_height(text.to_owned(), width.into()) as f32
            }),
            // The font of the Mac app has one size, and the text itself tells the languages apart.
            setting: Rc::new(|| NoteSetting {
                language: "",
                scale: 1.0,
            }),
        };
        SettingsPanel::new(kind, rows, height as f32, texts)
    }

    fn open(panel: SettingsPanel) -> Arc<Self> {
        Arc::new(Self {
            panel: Mutex::new(Owned(panel)),
        })
    }

    fn with<R>(&self, act: impl FnOnce(&mut SettingsPanel) -> R) -> R {
        act(&mut lock_unpoisoned(&self.panel).0)
    }

    /// Shows `rows` of a panel of `kind`, if that is what this one is and they are not the ones it has.
    fn show(&self, kind: PanelKind, rows: Vec<Row>) {
        self.with(|p| {
            if p.kind == kind && p.rows() != rows {
                p.set_rows(rows);
            }
        });
    }
}

#[uniffi::export]
impl PanelBridge {
    /// The settings on the Mac `hardware`; `speech_bytes` is what the speech models use on the disk.
    #[uniffi::constructor]
    pub fn settings(
        settings: Settings,
        hardware: HardwareState,
        speech_bytes: u64,
        height: f64,
        host: Arc<dyn PanelHost>,
    ) -> Arc<Self> {
        let rows = settings_core_rows(settings, hardware, speech_bytes);
        Self::open(Self::make(PanelKind::Settings, rows, height, host))
    }

    /// The playback statistics, with a dash for each fact until the first reading.
    #[uniffi::constructor]
    pub fn statistics(height: f64, host: Arc<dyn PanelHost>) -> Arc<Self> {
        let rows = StatisticsReading::rows(None);
        Self::open(Self::make(PanelKind::Statistics, rows, height, host))
    }

    /// The information of a picture or a 3D model.
    #[uniffi::constructor]
    pub fn image_info(facts: Vec<InfoRow>, height: f64, host: Arc<dyn PanelHost>) -> Arc<Self> {
        let facts: Vec<_> = facts.into_iter().map(Into::into).collect();
        let rows = image_info_rows(&facts, &by_id);
        Self::open(Self::make(PanelKind::ImageInfo, rows, height, host))
    }

    /// The phone remote: `clients` are the addresses of the connected phones.
    #[uniffi::constructor]
    pub fn remote(
        address: String,
        code: String,
        qr: Option<PhoneQr>,
        clients: Vec<String>,
        height: f64,
        host: Arc<dyn PanelHost>,
    ) -> Arc<Self> {
        let rows = remote_rows(&address, &code, &clients, &by_id);
        let mut panel = Self::make(PanelKind::Remote, rows, height, host);
        panel.remote_qr = matrix(qr);
        Self::open(panel)
    }

    /// All there is to paint and to describe now.
    pub fn scene(&self) -> PanelScene {
        self.with(|p| scene::of(p))
    }

    // New rows. Each does nothing on a panel of another kind, or when nothing changed; the scroll stays and the keyboard
    // stays on the same row.

    /// The settings changed, or the hardware, or the language, or the space the speech models use.
    pub fn set_settings(&self, settings: Settings, hardware: HardwareState, speech_bytes: u64) {
        self.show(
            PanelKind::Settings,
            settings_core_rows(settings, hardware, speech_bytes),
        );
    }

    /// A new reading, `None` while another file loads.
    pub fn set_statistics(&self, reading: Option<Arc<StatisticsReading>>) {
        self.show(
            PanelKind::Statistics,
            StatisticsReading::rows(reading.as_deref()),
        );
    }

    pub fn set_image_info(&self, facts: Vec<InfoRow>) {
        let facts: Vec<_> = facts.into_iter().map(Into::into).collect();
        self.show(PanelKind::ImageInfo, image_info_rows(&facts, &by_id));
    }

    pub fn set_remote(
        &self,
        address: String,
        code: String,
        qr: Option<PhoneQr>,
        clients: Vec<String>,
    ) {
        let (qr, rows) = (matrix(qr), remote_rows(&address, &code, &clients, &by_id));
        self.with(|p| {
            if p.kind == PanelKind::Remote {
                p.remote_qr = qr;
            }
        });
        self.show(PanelKind::Remote, rows);
    }

    /// The copy of the statistics: the title, then a line for each fact as shown.
    pub fn statistics_report(&self) -> String {
        self.with(|p| statistics_report(p.rows(), &by_id, "\n"))
    }

    pub fn set_height(&self, height: f64) {
        self.with(|p| p.set_height(height as f32));
    }

    // The pointer over the panel, in points from its top left corner.

    /// The pointer moved; `inside` when it is on the panel. Whether something of the panel changed.
    pub fn pointer_move(&self, x: f64, y: f64, inside: bool) -> bool {
        self.with(|p| {
            let part = if inside {
                p.hit(x as f32, y as f32)
            } else {
                None
            };
            // While a button is held only the part it went down on lights.
            let hot = part.filter(|part| p.pressed.is_none_or(|held| held == *part));
            std::mem::replace(&mut p.hot, hot) != hot
        })
    }

    pub fn pointer_down(&self, x: f64, y: f64) {
        self.with(|p| p.pressed = p.hit(x as f32, y as f32));
    }

    /// The button went up: a click when it is on the part it went down on.
    pub fn pointer_up(&self, x: f64, y: f64) -> PanelOutcome {
        self.with(|p| {
            let Some(held) = p.pressed.take() else {
                return PanelOutcome::None;
            };
            let part = p.hit(x as f32, y as f32);
            p.hot = part;
            if part == Some(held) {
                p.click(held).into()
            } else {
                PanelOutcome::None
            }
        })
    }

    /// Scrolls the rows down by `delta` points, the pointer being at `x`, `y`.
    pub fn wheel(&self, x: f64, y: f64, delta: f64) {
        self.with(|p| {
            if p.max_scroll() > 0.0 {
                p.scroll_by(delta as f32);
                p.hot = p.hit(x as f32, y as f32);
            }
        });
    }

    pub fn key(&self, key: PanelKeyInput) -> PanelOutcome {
        self.with(|p| {
            let focus_key = match key {
                PanelKeyInput::Left => PanelKey::Left,
                PanelKeyInput::Right => PanelKey::Right,
                PanelKeyInput::Up => PanelKey::Up,
                PanelKeyInput::Down => PanelKey::Down,
                PanelKeyInput::Tab { backwards } => PanelKey::Tab { backwards },
                PanelKeyInput::Activate => PanelKey::Activate,
                PanelKeyInput::PageUp => return scroll(p, Scroll::Page(-1)),
                PanelKeyInput::PageDown => return scroll(p, Scroll::Page(1)),
                PanelKeyInput::Home => return scroll(p, Scroll::Home),
                PanelKeyInput::End => return scroll(p, Scroll::End),
            };
            p.key(focus_key).into()
        })
    }

    // Assistive technology.

    /// Presses the item with this number, as a click would. Nothing when it is not there to be pressed.
    pub fn press(&self, id: i32) -> PanelOutcome {
        self.with(|p| {
            let part = p
                .parts()
                .into_iter()
                .map(|(part, _)| part)
                .find(|part| scene::part_number(*part, p.rows()) == id);
            part.map_or(PanelOutcome::None, |part| p.click(part).into())
        })
    }
}

fn scroll(panel: &mut SettingsPanel, key: Scroll) -> PanelOutcome {
    panel.scroll_key(key);
    PanelOutcome::None
}

#[cfg(test)]
mod tests;
