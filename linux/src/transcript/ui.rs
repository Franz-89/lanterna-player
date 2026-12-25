//! The transcript panel in the window: the model of `lanterna_core::panels::transcript` with the
//! words on it, measured with the fonts of the layer, and the pointer, the wheel, the keys and the
//! timers brought to it in its own coordinates.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::input::Platform;
use lanterna_core::menu::spoken_language_menu;
use lanterna_core::panels::transcript::{Label, Message, PanelKey, Part, TranscriptPanel};

use crate::app::state::{Inner, alive};
use crate::controls::layer::Tooltip;
use crate::controls::layout::Rect;
use crate::draw::paint::{self, Font};
use crate::i18n::{self, Key};
use crate::input::text_of;
use crate::speech::speech_ui::words;
use crate::theme;

/// How many lines beyond the visible ones a screen reader is told of.
pub(crate) const DESCRIBED_MARGIN: usize = 8;

/// How far a notch of the wheel moves the list.
const WHEEL_STEP: f32 = 54.0;

/// What the words of the panel are filled with.
#[derive(Default)]
pub(crate) struct Words {
    /// The spoken language of the settings; `None` finds it out.
    pub(crate) spoken: Option<String>,
    /// A TV plays the file.
    pub(crate) casting: bool,
}

/// What a tooltip of the panel names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tip {
    Button(Part),
    /// The message, whole: it may be elided.
    Message,
}

/// What the layer draws of the panel.
pub struct TranscriptView {
    pub(crate) model: TranscriptPanel,
    pub(crate) words: Words,
    /// The tooltip that is due now.
    pub(crate) tip: Option<Tip>,
}

impl Default for TranscriptView {
    fn default() -> TranscriptView {
        TranscriptView {
            model: TranscriptPanel::new(0.0, 0.0),
            words: Words::default(),
            tip: None,
        }
    }
}

impl TranscriptView {
    /// The words on a button, and what its tooltip and accessible name say.
    pub(crate) fn button_texts(&self, part: Part) -> Option<(String, String)> {
        let label = self.model.label(part)?;
        Some(button_texts(part, label, &self.words))
    }

    /// Why a button cannot be used, when the words on it do not say.
    pub(crate) fn why_off(&self, part: Part) -> Option<&'static str> {
        let for_the_tv = matches!(part, Part::Translate | Part::Language)
            && !self.model.enabled(part)
            && self.words.casting;
        for_the_tv.then(|| by_id("transcript_casting"))
    }

    /// The tooltip to draw and the edge it stands above, for a panel at `area` of the layer.
    pub(crate) fn tooltip(&self, area: Rect) -> Option<(Tooltip, f32)> {
        let (text, r) = match self.tip? {
            Tip::Button(part) => {
                let (_, name) = self.button_texts(part)?;
                let text = self.why_off(part).map_or(name, str::to_string);
                (text, self.model.part_rect(part)?)
            }
            Tip::Message => {
                let (message, r) = self.model.message()?;
                (message_text(message), r)
            }
        };
        let tip = Tooltip {
            text,
            chapter: None,
            anchor_x: area.x + r.x + r.w / 2.0,
            with_thumb: false,
            thumb: None,
            aspect: 1.0,
            prompt: None,
        };
        Some((tip, area.y + r.y))
    }
}

fn by_id(id: &str) -> &'static str {
    i18n::text_named(id).unwrap_or_default()
}

/// The words on a button and the whole of what it says.
fn button_texts(part: Part, label: Label, words: &Words) -> (String, String) {
    if part == Part::Language {
        let chosen = match &words.spoken {
            Some(code) => words::language_name(code),
            None => i18n::text(Key::SpeechLanguageAuto).to_string(),
        };
        let name = format!("{}: {chosen}", by_id(label.id));
        return (chosen, name);
    }
    let text = by_id(label.id).to_string();
    (text.clone(), text)
}

pub(crate) fn message_text(message: Message) -> String {
    match message {
        Message::Text(id) => by_id(id).to_string(),
        Message::Percent(id, percent) => by_id(id).replace("{percent}", &percent.to_string()),
        Message::Failed(fail) => {
            let failed = by_id("transcript_failed");
            match words::failure_reason(fail) {
                Some(reason) => format!("{failed} \u{2014} {reason}"),
                None => failed.to_string(),
            }
        }
        Message::TranslationFailed(fail) => words::translation_failure(fail),
    }
}

impl Inner {
    /// Calls the panel with the measurer of its lines: all that can move the list or change its
    /// height takes it. `None` without a panel.
    pub(crate) fn transcript_view<R>(
        &self,
        call: impl FnOnce(&mut TranscriptView, &mut dyn FnMut(&str, f32) -> f32) -> R,
    ) -> Option<R> {
        if self.layer.read(|m| m.transcript.is_none()) {
            return None;
        }
        let widget: gtk::Widget = self.layer.clone().upcast();
        let mut measure =
            |text: &str, width: f32| paint::wrapped_height(&widget, text, Font::BODY, width);
        self.layer
            .with(|m| m.transcript.as_mut().map(|view| call(view, &mut measure)))
    }

    /// Where the panel is in the layer; `None` when it is not on screen.
    pub(crate) fn transcript_area(&self) -> Option<Rect> {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.layer.read(|m| m.transcript_area(w, h))
    }

    /// The model takes the size the panel has now; true when that changed. A panel off screen
    /// keeps the last one.
    pub(crate) fn size_transcript(&self) -> bool {
        let Some(area) = self.transcript_area() else {
            return false;
        };
        self.transcript_view(|view, measure| {
            let before = (view.model.width, view.model.height);
            view.model.set_size(area.w, area.h, measure);
            before != (view.model.width, view.model.height)
        })
        .unwrap_or(false)
    }

    /// The interface language or the fonts changed: every height with them.
    pub(crate) fn transcript_fonts_changed(self: &Rc<Self>) {
        self.transcript_view(|view, measure| view.model.forget_heights(measure));
        self.transcript_surroundings();
        self.transcript_refresh();
    }

    /// A point of the layer as the model counts it, from the corner of the panel.
    fn transcript_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let area = self.transcript_area()?;
        area.contains(x, y).then_some((x - area.x, y - area.y))
    }

    /// The panel has the keys: it is on screen, shows its focus ring and nothing is over it.
    pub(crate) fn transcript_has_keys(&self) -> bool {
        !self.panel_open()
            && self.transcript_area().is_some()
            && self
                .layer
                .read(|m| m.transcript.as_ref().is_some_and(|v| v.model.focus_visible))
    }

    /// The keyboard is elsewhere: the ring goes.
    pub(crate) fn transcript_blur(&self) {
        let shown = self
            .layer
            .read(|m| m.transcript.as_ref().is_some_and(|v| v.model.focus_visible));
        if shown {
            self.layer.with(|m| {
                if let Some(view) = m.transcript.as_mut() {
                    view.model.focus_visible = false;
                }
            });
            self.layer.queue_draw();
        }
    }

    // ------------------------------------------------------------------ pointer

    /// The pointer moved, or left the panel or the window (`None`).
    pub(crate) fn transcript_hover(self: &Rc<Self>, at: Option<(f32, f32)>) {
        // Under Settings or the playlist the panel takes no pointer.
        let at = at.filter(|_| !self.panel_open());
        let point = at.and_then(|(x, y)| self.transcript_point(x, y));
        let widget: gtk::Widget = self.layer.clone().upcast();
        let Some((old, hot, on_message)) = self.layer.read(|m| {
            let view = m.transcript.as_ref()?;
            let hot = point.and_then(|(x, y)| view.model.hit(x, y));
            // Only a message too long to show whole has a tooltip; over an empty list it wraps.
            let on_message = hot.is_none()
                && !view.model.is_empty()
                && point.is_some_and(|(x, y)| {
                    view.model.message().is_some_and(|(message, r)| {
                        let text = message_text(message);
                        r.contains(x, y) && paint::text_width(&widget, &text, Font::BODY) > r.w
                    })
                });
            Some((view.model.hot, hot, on_message))
        }) else {
            return;
        };
        if old != hot {
            self.layer.with(|m| {
                if let Some(view) = m.transcript.as_mut() {
                    view.model.hot = hot;
                }
            });
            self.layer.queue_draw();
        }
        let tip = match hot {
            Some(Part::Line(_)) => None,
            Some(part) => Some(Tip::Button(part)),
            None => on_message.then_some(Tip::Message),
        };
        if self.transcript.borrow().tip == tip {
            return;
        }
        self.transcript_tip_clear();
        let Some(tip) = tip else {
            return;
        };
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::BAR_TOOLTIP_DELAY, move || {
            alive(&weak, |i| {
                i.transcript.borrow_mut().tip_timer = None;
                i.show_transcript_tip(Some(tip));
            })
        });
        let mut t = self.transcript.borrow_mut();
        t.tip = Some(tip);
        t.tip_timer = Some(id);
    }

    /// Takes the tooltip of the panel away and ends the wait for it.
    pub(crate) fn transcript_tip_clear(&self) {
        let timer = {
            let mut t = self.transcript.borrow_mut();
            t.tip = None;
            t.tip_timer.take()
        };
        if let Some(timer) = timer {
            timer.remove();
        }
        self.show_transcript_tip(None);
    }

    fn show_transcript_tip(&self, tip: Option<Tip>) {
        if self
            .layer
            .read(|m| m.transcript.as_ref().is_none_or(|v| v.tip == tip))
        {
            return;
        }
        self.layer.with(|m| {
            if let Some(view) = m.transcript.as_mut() {
                view.tip = tip;
            }
        });
        self.layer.queue_draw();
    }

    /// A press on the panel stays in it. False when it is elsewhere.
    pub(crate) fn transcript_press(
        self: &Rc<Self>,
        gesture: &gtk::GestureDrag,
        x: f32,
        y: f32,
    ) -> bool {
        let Some((px, py)) = self.transcript_point(x, y) else {
            return false;
        };
        // Neither a click that pauses nor a drag of the window.
        gesture.set_state(gtk::EventSequenceState::Claimed);
        self.cancel_click();
        // The keys are the player's again, also after a press on nothing or on a button that is off.
        self.focus_clear();
        self.layer.with(|m| {
            if let Some(view) = m.transcript.as_mut() {
                view.model.pressed = view.model.hit(px, py);
            }
        });
        self.transcript_tip_clear();
        self.layer.queue_draw();
        true
    }

    /// The end of a press that began on the panel.
    pub(crate) fn transcript_release(self: &Rc<Self>, x: f32, y: f32) -> bool {
        let point = self.transcript_point(x, y);
        let pressed = self.layer.read(|m| {
            m.transcript
                .as_ref()
                .is_some_and(|v| v.model.pressed.is_some())
        });
        if !pressed {
            return false;
        }
        let outcome = self.transcript_view(|view, _| {
            let part = view.model.pressed.take()?;
            let released = point.and_then(|(x, y)| view.model.hit(x, y));
            (released == Some(part)).then(|| view.model.click(part))
        });
        self.layer.queue_draw();
        if let Some(outcome) = outcome.flatten() {
            self.transcript_outcome(outcome);
            self.transcript_changed();
        }
        true
    }

    /// The press ended without a release.
    pub(crate) fn transcript_cancel(&self) {
        self.layer.with(|m| {
            if let Some(view) = m.transcript.as_mut() {
                view.model.pressed = None;
            }
        });
        self.layer.queue_draw();
    }

    /// The wheel over the panel scrolls it, `delta` in notches, positive down. False when it
    /// turned elsewhere.
    pub(crate) fn transcript_wheel(self: &Rc<Self>, delta: f64) -> bool {
        let mouse = self.s.borrow().mouse;
        let over = mouse.is_some_and(|(x, y)| self.transcript_point(x, y).is_some());
        if !over || self.panel_open() {
            return false;
        }
        let by = delta as f32 * WHEEL_STEP;
        self.transcript_view(|view, measure| view.model.scroll_by(by, Instant::now(), measure));
        self.transcript_changed();
        true
    }

    // ------------------------------------------------------------------ keys

    /// A key while the panel has them. False: it is for the player.
    pub(crate) fn transcript_key(
        self: &Rc<Self>,
        key: gdk::Key,
        state: gdk::ModifierType,
        repeat: bool,
    ) -> bool {
        let other = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK;
        if state.intersects(other) || !self.transcript_has_keys() {
            return false;
        }
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let key = match key {
            gdk::Key::Up | gdk::Key::KP_Up => PanelKey::Line(-1),
            gdk::Key::Down | gdk::Key::KP_Down => PanelKey::Line(1),
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => PanelKey::Page(-1),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => PanelKey::Page(1),
            gdk::Key::Home | gdk::Key::KP_Home => PanelKey::Home,
            gdk::Key::End | gdk::Key::KP_End => PanelKey::End,
            gdk::Key::Escape => PanelKey::Escape,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space if repeat => return true,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => PanelKey::Activate,
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab => PanelKey::Tab {
                backwards: shift || key == gdk::Key::ISO_Left_Tab,
            },
            _ => return false,
        };
        if let PanelKey::Tab { backwards } = key {
            let leaves = self.layer.read(|m| {
                m.transcript
                    .as_ref()
                    .is_some_and(|v| v.model.tab_leaves(backwards))
            });
            if leaves && self.focus_bar_end(backwards) {
                return true;
            }
        }
        if let Some(outcome) = self.transcript_view(|view, measure| view.model.key(key, measure)) {
            self.transcript_outcome(outcome);
            self.transcript_changed();
        }
        true
    }

    /// Tab comes into the panel from the player. False when it has no stop to give.
    pub(crate) fn transcript_enter(self: &Rc<Self>, backwards: bool) -> bool {
        if self.panel_open() || self.transcript_area().is_none() || self.transcript_has_keys() {
            return false;
        }
        // The ring of the bar goes first: afterwards it would take the panel's with it.
        self.focus_clear();
        let entered = self
            .transcript_view(|view, measure| {
                view.model.key(PanelKey::Tab { backwards }, measure);
                view.model.focus_visible
            })
            .unwrap_or(false);
        if entered {
            self.transcript_changed();
        }
        entered
    }

    /// Carries out what a click on the part does, for a screen reader; the ring stays as it was.
    pub(crate) fn transcript_invoke(self: &Rc<Self>, part: Part) {
        // It may still hold a line or a button that a panel now covers.
        if self.panel_open() || self.transcript_area().is_none() {
            return;
        }
        let outcome = self.transcript_view(|view, _| {
            let ring = view.model.focus_visible;
            let outcome = view.model.click(part);
            view.model.focus_visible = ring;
            outcome
        });
        if let Some(outcome) = outcome {
            self.transcript_outcome(outcome);
            self.transcript_changed();
        }
    }

    /// Enter on the accessible element of a part, while the panel shows its ring.
    pub(crate) fn transcript_activate_focused(self: &Rc<Self>) -> bool {
        if !self.transcript_has_keys() {
            return false;
        }
        let part = self
            .layer
            .read(|m| m.transcript.as_ref().map(|v| v.model.focus));
        if let Some(part) = part {
            self.transcript_invoke(part);
        }
        true
    }

    /// The choices of the Language or the Translate button, above it.
    pub(crate) fn transcript_menu(self: &Rc<Self>, part: Part) {
        let Some(area) = self.transcript_area() else {
            return;
        };
        let Some(r) = self
            .layer
            .read(|m| m.transcript.as_ref()?.model.part_rect(part))
        else {
            return;
        };
        let entries = {
            let settings = self.controller.settings();
            if part == Part::Language {
                let chosen = settings.speech_language.as_deref();
                spoken_language_menu(chosen, Platform::Linux, &text_of)
            } else {
                self.transcript.borrow().language_menu()
            }
        };
        let at = gdk::Rectangle::new(
            (area.x + r.x) as i32,
            (area.y + r.y) as i32,
            r.w as i32,
            r.h as i32,
        );
        self.transcript_tip_clear();
        self.popup_panel_menu(&entries, at);
    }

    // ------------------------------------------------------------------ time

    /// Runs only while the model waits for the time: a paused list or a notice.
    pub(crate) fn transcript_timer(self: &Rc<Self>) {
        let old = self.transcript.borrow_mut().timer.take();
        if let Some(old) = old {
            old.remove();
        }
        let now = Instant::now();
        let wait = self.layer.read(|m| {
            let model = &m.transcript.as_ref()?.model;
            model.needs_tick().then(|| {
                model.next_tick().map_or(Duration::from_secs(1), |at| {
                    at.saturating_duration_since(now)
                })
            })
        });
        let Some(wait) = wait else {
            return;
        };
        let wait = wait.clamp(Duration::from_millis(20), Duration::from_secs(60));
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(wait, move || {
            alive(&weak, |i| {
                i.transcript.borrow_mut().timer = None;
                let moved = i
                    .transcript_view(|view, measure| view.model.tick(Instant::now(), measure))
                    .unwrap_or(false);
                if moved {
                    i.transcript_changed();
                } else {
                    i.transcript_timer();
                }
            })
        });
        self.transcript.borrow_mut().timer = Some(id);
    }
}
