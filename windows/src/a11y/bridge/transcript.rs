//! UI Automation: the transcript panel. A pane with the lines as a list (those in sight and around,
//! the playing one selected), the message of the panel as text and then its buttons.

use lanterna_core::controls::Rect as ModelRect;
use lanterna_core::panels::transcript::Part;

use crate::a11y::uia::{ElemId, Info, Role};
use crate::app::App;
use crate::draw::Ui;
use crate::strings;
use crate::transcript::{DESCRIBED_MARGIN, TranscriptView};

impl App {
    /// The panel while it is on screen and no overlay is over it.
    fn transcript_on_screen(&self) -> Option<(&Ui, &TranscriptView)> {
        if self.overlay_hides_bar() {
            return None;
        }
        let ui = self.ui.as_ref()?;
        ui.transcript_area()?;
        Some((ui, ui.transcript.as_ref()?))
    }

    pub(crate) fn transcript_roots(&self) -> Option<ElemId> {
        self.transcript_on_screen().map(|_| ElemId::TranscriptPane)
    }

    pub(crate) fn transcript_children(&self, id: ElemId) -> Vec<ElemId> {
        let Some((_, view)) = self.transcript_on_screen() else {
            return Vec::new();
        };
        let model = &view.model;
        match id {
            ElemId::TranscriptPane => {
                let list = (!model.is_empty()).then_some(ElemId::TranscriptList);
                let message = model.message().map(|_| ElemId::TranscriptMessage);
                list.into_iter()
                    .chain(message)
                    .chain(model.buttons().map(ElemId::TranscriptButton))
                    .collect()
            }
            ElemId::TranscriptList => model
                .described_lines(DESCRIBED_MARGIN)
                .into_iter()
                .map(ElemId::TranscriptLine)
                .collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn transcript_info(&self, id: ElemId) -> Option<Info> {
        let (ui, view) = self.transcript_on_screen()?;
        let model = &view.model;
        let to_screen = |r: ModelRect| {
            ui.transcript_rect_to_px(r)
                .map_or([0.0; 4], |r| self.screen_rect(r))
        };
        let title = strings::text_by_id("transcript").unwrap_or_default();
        let keys = self.transcript_has_keys();
        let info = match id {
            ElemId::TranscriptPane => {
                let mut i = Info::new(title, Role::Pane, "TranscriptPanel");
                i.rect = to_screen(ModelRect::new(0.0, 0.0, model.width, model.height));
                i
            }
            ElemId::TranscriptList => {
                let mut i = Info::new(title, Role::List, "TranscriptList");
                i.rect = to_screen(model.list_rect());
                i
            }
            ElemId::TranscriptLine(index) => {
                let line = model.line(index)?;
                let translation = line
                    .translation
                    .as_ref()
                    .filter(|_| model.translations_shown());
                let time = lanterna_core::common::time_format::format_clock(line.start);
                let name = match translation {
                    Some(translation) => format!("{time} {}\n{translation}", line.text),
                    None => format!("{time} {}", line.text),
                };
                let mut i = Info::new(name, Role::ListItem, format!("TranscriptLine{index}"));
                let rect = model.part_rect(Part::Line(index));
                i.rect = rect.map_or([0.0; 4], to_screen);
                i.offscreen = rect.is_none();
                i.invoke = true;
                i.focusable = true;
                i.focused = keys && model.focus == Part::Line(index);
                i.selected = Some(model.current() == Some(index));
                i
            }
            ElemId::TranscriptMessage => {
                let (text, r) = view.message()?;
                let mut i = Info::new(text, Role::Text, "TranscriptMessage");
                i.rect = to_screen(ModelRect::new(r.x, r.y, r.w, r.h));
                i
            }
            ElemId::TranscriptButton(part) => {
                let (_, name) = view.button_texts(part)?;
                let mut i = Info::new(name, Role::Button, format!("Transcript{part:?}"));
                i.rect = to_screen(model.part_rect(part)?);
                i.enabled = model.enabled(part);
                i.help = view.why_off(part).map(str::to_string);
                i.invoke = true;
                i.focusable = i.enabled;
                i.focused = keys && model.focus == part;
                i.toggle = (part == Part::ShowTranslations).then(|| model.translations_shown());
                i
            }
            _ => return None,
        };
        Some(info)
    }

    /// The element of the panel under a client point.
    pub(crate) fn transcript_elem_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let (ui, view) = self.transcript_on_screen()?;
        let (x, y) = ui.transcript_point(x, y)?;
        if let Some(part) = view.model.hit(x, y) {
            return Some(ElemId::of_part(part));
        }
        let on_message = view.message().is_some_and(|(_, r)| r.contains(x, y));
        Some(if on_message {
            ElemId::TranscriptMessage
        } else {
            ElemId::TranscriptPane
        })
    }

    /// Carries out what a click on the part does; the keyboard stays where it was.
    pub(crate) fn uia_invoke_transcript(&mut self, part: Part) -> bool {
        // A provider the screen reader still holds cannot act under Settings or the playlist.
        if self.transcript_on_screen().is_none() {
            return false;
        }
        let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut()) else {
            return false;
        };
        if !view.model.enabled(part) {
            return false;
        }
        let ring = view.model.focus_visible;
        let outcome = view.model.click(part);
        view.model.focus_visible = ring;
        self.transcript_outcome(outcome);
        self.transcript_changed();
        true
    }
}
