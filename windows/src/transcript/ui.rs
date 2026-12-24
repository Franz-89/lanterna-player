//! The transcript panel in the compositor: the model of `lanterna_core::panels::transcript` with the
//! fonts that measure it, where it sits in the window and the words on it. Laying out and measuring
//! need no graphics device.

use std::cell::Cell;
use std::time::Instant;

use lanterna_core::common::audio_window;
use lanterna_core::panels::transcript::{Label, Message, Part, TranscriptPanel, View};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;

use crate::controls::bottom_bar::BarMode;
use crate::draw::Ui;
use crate::draw::gfx::{Align, Fonts, Result};
use crate::platform::util::Rect;
use crate::speech::speech_ui::words;
use crate::strings::{self, Key, Lang};
use crate::theme;

/// What the words of the panel are filled with.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Words {
    /// The spoken language of the settings; `None` finds it out.
    pub spoken: Option<String>,
    /// A TV plays the file.
    pub casting: bool,
}

/// What Windows needs to draw and measure the model.
pub(crate) struct TranscriptView {
    pub(crate) model: TranscriptPanel,
    pub(crate) words: Words,
    /// The pixels are behind the model.
    pub(crate) dirty: Cell<bool>,
    pub(crate) fonts: Fonts,
    /// The words of the lines: what they are measured and drawn with.
    pub(crate) text: IDWriteTextFormat,
    /// The message over an empty list.
    pub(crate) centred: IDWriteTextFormat,
}

fn formats(lang: Lang) -> Result<(Fonts, IDWriteTextFormat, IDWriteTextFormat)> {
    let fonts = Fonts::for_language(lang)?;
    let text = fonts.wrapped(theme::FONT_BODY, Align::Left, lang)?;
    let centred = fonts.wrapped(theme::FONT_BODY, Align::Center, lang)?;
    Ok((fonts, text, centred))
}

/// The height the model asks for: the one the text is drawn with.
fn measure<'a>(
    fonts: &'a Fonts,
    format: &'a IDWriteTextFormat,
) -> impl FnMut(&str, f32) -> f32 + 'a {
    move |text, width| fonts.wrapped_height(text, format, width).unwrap_or(0.0)
}

impl TranscriptView {
    fn new(width: f32, height: f32) -> Result<TranscriptView> {
        let (fonts, text, centred) = formats(strings::language())?;
        Ok(TranscriptView {
            model: TranscriptPanel::new(width, height),
            words: Words::default(),
            dirty: Cell::new(true),
            fonts,
            text,
            centred,
        })
    }

    /// Calls the model with the measurer of the panel: all that can move the list or change its
    /// height takes it.
    pub(crate) fn measured<R>(
        &mut self,
        call: impl FnOnce(&mut TranscriptPanel, &mut dyn FnMut(&str, f32) -> f32) -> R,
    ) -> R {
        let mut measure = measure(&self.fonts, &self.text);
        call(&mut self.model, &mut measure)
    }

    pub(crate) fn update(&mut self, view: View<'_>, words: Words, now: Instant) {
        self.words = words;
        self.measured(|model, measure| model.update(view, now, measure));
        self.dirty.set(true);
    }

    fn set_size(&mut self, width: f32, height: f32) {
        let before = (self.model.width, self.model.height);
        self.measured(|model, measure| model.set_size(width, height, measure));
        if before != (self.model.width, self.model.height) {
            self.dirty.set(true);
        }
    }

    /// The interface language or the scale changed: the fonts and every height with them.
    pub(crate) fn refresh_fonts(&mut self) -> Result<()> {
        (self.fonts, self.text, self.centred) = formats(strings::language())?;
        self.measured(|model, measure| model.forget_heights(measure));
        self.dirty.set(true);
        Ok(())
    }

    /// The words drawn on a button that has `room` dips for them: the Language one says what it
    /// is where that fits, else only what is chosen.
    pub(crate) fn drawn_text(&self, part: Part, room: f32) -> Option<String> {
        let (text, name) = self.button_texts(part)?;
        let whole = part == Part::Language && self.fonts.measure(&name, &self.fonts.button) <= room;
        Some(if whole { name } else { text })
    }

    /// The words on a button, and what its tooltip and accessible name say.
    pub(crate) fn button_texts(&self, part: Part) -> Option<(String, String)> {
        let label = self.model.label(part)?;
        Some(button_texts(part, label, &self.words))
    }

    /// Why a button cannot be used, when the words on it do not say.
    pub(crate) fn why_off(&self, part: Part) -> Option<&'static str> {
        off_for_the_tv(part, self.model.enabled(part), self.words.casting)
            .then(|| strings::text_by_id("transcript_casting").unwrap_or_default())
    }

    /// The message and where it is, when it is too long to show whole: only then does it have a
    /// tooltip.
    pub(crate) fn message_tooltip(&self) -> Option<(String, Rect)> {
        // Over an empty list it wraps.
        let (text, r) = self.message().filter(|_| !self.model.is_empty())?;
        (self.fonts.measure(&text, &self.fonts.body_ellipsis) > r.w).then_some((text, r))
    }

    pub(crate) fn tooltip(&self, part: Part) -> Option<String> {
        let (_, name) = self.button_texts(part)?;
        Some(self.why_off(part).map_or(name, str::to_string))
    }

    /// What the panel says about its state, and where.
    pub(crate) fn message(&self) -> Option<(String, Rect)> {
        let (message, r) = self.model.message()?;
        Some((message_text(message), Rect::new(r.x, r.y, r.w, r.h)))
    }
}

/// A button that is off because a TV plays the file.
fn off_for_the_tv(part: Part, enabled: bool, casting: bool) -> bool {
    matches!(part, Part::Translate | Part::Language) && !enabled && casting
}

fn by_id(id: &str) -> &'static str {
    strings::text_by_id(id).unwrap_or_default()
}

fn filled(id: &str, name: &str, value: &str) -> String {
    by_id(id).replace(&format!("{{{name}}}"), value)
}

/// The words on a button and the whole of what it says.
fn button_texts(part: Part, label: Label, words: &Words) -> (String, String) {
    if part == Part::Language {
        let chosen = match &words.spoken {
            Some(code) => words::language_name(code),
            None => strings::text(Key::SpeechLanguageAuto).to_string(),
        };
        let name = format!("{}: {chosen}", by_id(label.id));
        return (chosen, name);
    }
    let mut text = by_id(label.id).to_string();
    if let Some(percent) = label.percent {
        text = text.replace("{percent}", &percent.to_string());
    }
    (text.clone(), text)
}

pub(crate) fn message_text(message: Message) -> String {
    match message {
        Message::Text(id) => by_id(id).to_string(),
        Message::Percent(id, percent) => filled(id, "percent", &percent.to_string()),
        Message::Failed(fail) => {
            let failed = by_id("transcript_failed");
            match words::failure_reason(fail) {
                Some(reason) => format!("{failed} — {reason}"),
                None => failed.to_string(),
            }
        }
        Message::TranslationFailed(fail) => words::translation_failure(fail),
    }
}

impl Ui {
    /// The panel exists while the window has it open. True when it was made now, with nothing
    /// to show yet.
    pub(crate) fn sync_transcript_view(&mut self) -> bool {
        if !self.audio_panel {
            self.transcript = None;
        } else if self.transcript.is_none() {
            let (w, h) = self.client_dip();
            let r = audio_window::panel_rect(w, h);
            match TranscriptView::new(r.w, r.h) {
                Ok(view) => {
                    self.transcript = Some(view);
                    return true;
                }
                Err(e) => log::error!("cannot make the transcript panel: {e}"),
            }
        }
        false
    }

    /// The panel on screen has something new to paint.
    pub(crate) fn transcript_stale(&self) -> bool {
        self.transcript_area().is_some()
            && self
                .transcript
                .as_ref()
                .is_some_and(|view| view.dirty.get())
    }

    /// Where the panel is in the client area, in dip; `None` when it is not on screen.
    pub(crate) fn transcript_area(&self) -> Option<Rect> {
        let shown = self.audio.is_some() && self.audio_panel && self.bar.mode == BarMode::Compact;
        if !shown || self.transcript.is_none() {
            return None;
        }
        let (w, h) = self.client_dip();
        let r = audio_window::panel_rect(w, h);
        Some(Rect::new(r.x, r.y, r.w, r.h))
    }

    /// The model takes the size the panel has now. A panel off screen keeps the last one.
    pub(crate) fn size_transcript(&mut self) {
        if let Some(area) = self.transcript_area()
            && let Some(view) = &mut self.transcript
        {
            view.set_size(area.w, area.h);
        }
    }

    /// Client pixels as the model counts them: dips from the corner of the panel.
    pub(crate) fn transcript_point(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let area = self.transcript_area()?;
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        area.contains(x, y).then_some((x - area.x, y - area.y))
    }

    /// A rectangle of the model in client pixels.
    pub(crate) fn transcript_rect_to_px(&self, r: lanterna_core::controls::Rect) -> Option<Rect> {
        let area = self.transcript_area()?;
        let s = self.scale;
        Some(Rect::new(
            (area.x + r.x) * s,
            (area.y + r.y) * s,
            r.w * s,
            r.h * s,
        ))
    }

    pub(crate) fn transcript_part_px(&self, part: Part) -> Option<Rect> {
        let r = self.transcript.as_ref()?.model.part_rect(part)?;
        self.transcript_rect_to_px(r)
    }
}

#[cfg(test)]
mod tests;
