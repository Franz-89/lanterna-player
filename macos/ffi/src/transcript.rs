//! The transcript of an audio file and the panel under the compact player. What to do is decided by
//! [`lanterna_core::transcript::controller`] and what the panel shows by
//! [`lanterna_core::panels::transcript`]; Swift draws the [`TranscriptSnapshot`], reports the pointer and the
//! keys, and carries out the [`TranscriptCommand`] it gets back. The methods are those of [`SpeechController`]:
//! the transcript shares its runner, its events and its questions with the subtitles.
//!
//! The panel is only touched from the main thread. Its heights are measured by Swift through [`TextMeasurer`],
//! also while the controller is locked: a measurer must not call back into the core.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use lanterna_core::common::time_format::format_clock;
use lanterna_core::panels::transcript::{
    Message, Notice, Outcome, PanelKey, Part, TranscriptPanel, View,
};
use lanterna_core::settings::Settings;
use lanterna_core::subtitles::controller::Notice as SubtitleNotice;
use lanterna_core::transcript::controller::{Action, Controller, Input, Media};
use lanterna_core::transcript::lines::{Line, to_txt};
use lanterna_core::transcript::save::{self, Format, suggested_name};

use crate::menu;
use crate::speech::logic;
use crate::speech_ctl::{SpeechController, SpeechFail, SpeechMessage, lock, message_for};
use crate::strings;
use crate::{LayoutRect, MenuEntry};

/// How many lines beyond the visible ones are given to Swift: a screen reader is told of them.
const MARGIN: usize = 8;

// ----- what the transcript keeps between two reports

/// The load the controller counts by, as it was last told, and whether another file is being opened.
#[derive(Default)]
struct Loads {
    number: u64,
    opening: bool,
}

impl Loads {
    /// True when the panel shows, or is about to show, another file than before.
    fn told(&mut self, input: &Input<'_>) -> bool {
        // The next file of a list comes without having been announced.
        let another = match *input {
            Input::Opening { .. } | Input::Closed { .. } => true,
            Input::Loaded { file, .. } => file != self.number,
            _ => false,
        };
        match *input {
            Input::Opening { file } => (self.number, self.opening) = (file, true),
            Input::OpenRefused { loading } => self.opening &= loading,
            Input::Loaded { file, .. } | Input::Closed { file } => {
                (self.number, self.opening) = (file, false);
            }
            _ => {}
        }
        another
    }

    /// The number to tell the loaded file again with, for the controller to take it as the same one; `None`
    /// while another file is being opened.
    fn again(&self) -> Option<u64> {
        (!self.opening).then_some(self.number)
    }
}

/// What a report of the player says about the loaded file that the controller has not heard.
#[derive(Debug, PartialEq)]
enum News {
    /// The length became known: the file is told again, as the load of this number.
    Length(u64),
    Stream(u32),
}

fn news(
    media: &Media,
    duration: f64,
    same_path: bool,
    stream: Option<u32>,
    again: Option<u64>,
) -> Option<News> {
    if media.duration <= 0.0
        && duration > 0.0
        && same_path
        && let Some(number) = again
    {
        return Some(News::Length(number));
    }
    stream
        .filter(|_| stream != media.audio_index)
        .map(News::Stream)
}

/// The loaded file, as the player reports it.
pub(crate) struct Loaded {
    pub(crate) media: Media,
    pub(crate) tracks: Vec<lanterna_core::Track>,
}

pub(crate) struct Transcription {
    pub(crate) controller: Controller,
    /// What the subtitle controller was last told of this one (`busy`).
    pub(crate) reported_busy: bool,
    /// What this one was last told of the subtitle controller (`deleting`).
    pub(crate) reported_deleting: bool,
    pub(crate) loaded: Option<Loaded>,
    loads: Loads,
    /// Counts the files: the panel forgets what it shows when it moves.
    pub(crate) files: u64,
}

impl Transcription {
    pub(crate) fn new(recognition: bool) -> Transcription {
        Transcription {
            controller: Controller::new(recognition),
            reported_busy: false,
            reported_deleting: false,
            loaded: None,
            loads: Loads::default(),
            files: 0,
        }
    }

    /// Takes `input`; true with it when another file is, or is about to be, the one of the panel.
    pub(crate) fn on(&mut self, input: Input<'_>) -> (bool, Vec<Action>) {
        let another = self.loads.told(&input);
        (another, self.controller.on(input))
    }

    /// What a report of the player says that the controller has to hear.
    pub(crate) fn report(
        &mut self,
        path: Option<&str>,
        duration: f64,
        audio: Option<i64>,
    ) -> Option<Input<'static>> {
        let again = self.loads.again();
        let loaded = self.loaded.as_mut()?;
        let same_path = path == Some(loaded.media.path.as_str());
        let stream = same_path
            .then(|| lanterna_core::subtitles::source::audio_stream_index(&loaded.tracks, audio))
            .flatten();
        match news(&loaded.media, duration, same_path, stream, again)? {
            News::Length(file) => {
                loaded.media.duration = duration;
                loaded.media.audio_index = stream.or(loaded.media.audio_index);
                Some(Input::Loaded {
                    file,
                    media: loaded.media.clone(),
                })
            }
            News::Stream(stream) => {
                loaded.media.audio_index = Some(stream);
                Some(Input::AudioStream(Some(stream)))
            }
        }
    }
}

/// Writes the language chosen among `actions` into `settings`; true when there was one. It comes before
/// anything else of them: the next `Surroundings` of the controller must carry it, or the old language comes
/// back and drops the translation just asked for.
pub(crate) fn keep_language(settings: &mut Settings, actions: &[Action]) -> bool {
    let mut kept = false;
    for action in actions {
        if let Action::KeepTranscriptLanguage(code) = action {
            settings.transcript_language = Some(code.clone());
            kept = true;
        }
    }
    kept
}

// ----- the panel

/// The height of `text` wrapped in `width`, in the font the lines are drawn with. Called while the core is
/// busy: it only measures.
#[uniffi::export(with_foreign)]
pub trait TextMeasurer: Send + Sync {
    fn measure(&self, text: String, width: f64) -> f64;
}

fn measuring(measurer: &Arc<dyn TextMeasurer>) -> impl FnMut(&str, f32) -> f32 + '_ {
    move |text, width| measurer.measure(text.to_string(), width.into()) as f32
}

/// The panel while the window has it open.
pub(crate) struct Panel {
    model: TranscriptPanel,
    /// The file the model shows (`Transcription::files`).
    file: u64,
    /// The last state message a screen reader was told of.
    said: Option<Message>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranscriptPart {
    Language,
    Start,
    Stop,
    Translate,
    StopTranslation,
    ShowTranslations,
    Copy,
    Save,
    Line { index: u32 },
}

impl From<Part> for TranscriptPart {
    fn from(part: Part) -> Self {
        match part {
            Part::Language => TranscriptPart::Language,
            Part::Start => TranscriptPart::Start,
            Part::Stop => TranscriptPart::Stop,
            Part::Translate => TranscriptPart::Translate,
            Part::StopTranslation => TranscriptPart::StopTranslation,
            Part::ShowTranslations => TranscriptPart::ShowTranslations,
            Part::Copy => TranscriptPart::Copy,
            Part::Save => TranscriptPart::Save,
            Part::Line(index) => TranscriptPart::Line {
                index: index as u32,
            },
        }
    }
}

impl From<TranscriptPart> for Part {
    fn from(part: TranscriptPart) -> Self {
        match part {
            TranscriptPart::Language => Part::Language,
            TranscriptPart::Start => Part::Start,
            TranscriptPart::Stop => Part::Stop,
            TranscriptPart::Translate => Part::Translate,
            TranscriptPart::StopTranslation => Part::StopTranslation,
            TranscriptPart::ShowTranslations => Part::ShowTranslations,
            TranscriptPart::Copy => Part::Copy,
            TranscriptPart::Save => Part::Save,
            TranscriptPart::Line { index } => Part::Line(index as usize),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptRow {
    pub index: u32,
    pub time: String,
    pub text: String,
    pub translation: Option<String>,
    /// The line at the playback position.
    pub current: bool,
    /// The whole row, also the part of it that is out of the list.
    pub frame: LayoutRect,
    pub time_frame: LayoutRect,
    pub text_frame: LayoutRect,
    pub translation_frame: Option<LayoutRect>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptButton {
    pub part: TranscriptPart,
    pub frame: LayoutRect,
    /// The words on the button. The Language one adds what is chosen: see `TranscriptSnapshot::spoken`.
    pub title: String,
    pub enabled: bool,
    /// A toggle that is on.
    pub on: bool,
    /// Why the button cannot be used, when its words do not say: the tooltip and the accessible hint.
    pub why_off: Option<String>,
}

/// What the panel says about its state, for Swift to word.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TranscriptMessage {
    Text {
        text: String,
    },
    /// `text`, then the reason when there is one to say.
    Failed {
        text: String,
        fail: Option<SpeechFail>,
    },
    TranslationFailed {
        message: SpeechMessage,
    },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptNote {
    pub message: TranscriptMessage,
    pub frame: LayoutRect,
}

/// All there is to draw, in the coordinates of the panel, `y` growing downwards.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptSnapshot {
    /// The area the lines scroll in.
    pub list: LayoutRect,
    /// The lines near the view, the playing one and the focused one, in order.
    pub rows: Vec<TranscriptRow>,
    /// The number of lines of the whole text.
    pub lines: u32,
    pub buttons: Vec<TranscriptButton>,
    /// Over the list while there are no lines, else in the footer.
    pub note: Option<TranscriptNote>,
    /// The scroll bar, when the lines do not fit.
    pub thumb: Option<LayoutRect>,
    pub hot: Option<TranscriptPart>,
    pub pressed: Option<TranscriptPart>,
    /// The part with the keyboard focus, while its ring shows.
    pub focus: Option<TranscriptPart>,
    /// The spoken language of the settings; `None` finds it out.
    pub spoken: Option<String>,
    /// Seconds after which the panel wants a tick; `None` while it waits for nothing.
    pub tick_after: Option<f64>,
}

/// What a click or a key asks of Swift.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TranscriptCommand {
    Nothing,
    /// Close the panel.
    Close,
    Seek {
        seconds: f64,
    },
    /// Show the languages to translate into at the button.
    TranslateMenu {
        frame: LayoutRect,
    },
    /// Show the spoken languages at the button.
    LanguageMenu {
        frame: LayoutRect,
    },
    /// Put `text` on the clipboard and report the outcome with `transcript_notice`.
    Copy {
        text: String,
    },
    /// Ask where to save: `transcript_save_begin`.
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranscriptKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Activate,
    Escape,
    Tab { backwards: bool },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptKeyResult {
    pub command: TranscriptCommand,
    /// Tab would go round: the focus goes to the stops of the window instead.
    pub leaves: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranscriptNotice {
    Copied,
    CopyFailed,
    Saved,
    SaveFailed,
}

impl From<TranscriptNotice> for Notice {
    fn from(notice: TranscriptNotice) -> Self {
        match notice {
            TranscriptNotice::Copied => Notice::Copied,
            TranscriptNotice::CopyFailed => Notice::CopyFailed,
            TranscriptNotice::Saved => Notice::Saved,
            TranscriptNotice::SaveFailed => Notice::SaveFailed,
        }
    }
}

/// What the save dialog offers.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptSaveOffer {
    /// The folder of the audio file.
    pub folder: Option<String>,
    pub name: String,
}

/// What is written once the user has chosen where: what the panel had when Save was pressed.
pub(crate) struct Saving {
    lines: Vec<Line>,
    translations: bool,
}

/// The ids of what Copy and Save came to: they are announced when they show, not as states.
const NOTICES: [&str; 4] = [
    "transcript_copied",
    "transcript_copy_failed",
    "transcript_saved",
    "transcript_save_failed",
];

/// What to tell a screen reader when the panel says `now` and it was last told `said`: the message to
/// announce and what it has been told then. A percent that moves is the same message.
fn worth_saying(said: Option<Message>, now: Option<Message>) -> (Option<Message>, Option<Message>) {
    let same = |a: Message, b: Message| match (a, b) {
        (Message::Percent(a, _), Message::Percent(b, _)) => a == b,
        (a, b) => a == b,
    };
    match now {
        Some(Message::Text(id)) if NOTICES.contains(&id) => (None, said),
        Some(now) if said.is_some_and(|said| same(said, now)) => (None, Some(now)),
        now => (now, now),
    }
}

fn by_id(id: &'static str) -> String {
    strings::by_id(id).to_string()
}

fn words(message: Message) -> TranscriptMessage {
    match message {
        Message::Text(id) => TranscriptMessage::Text { text: by_id(id) },
        Message::Percent(id, percent) => TranscriptMessage::Text {
            text: by_id(id).replace("{percent}", &percent.to_string()),
        },
        Message::Failed(fail) => TranscriptMessage::Failed {
            text: by_id("transcript_failed"),
            fail: (fail != crate::speech::Fail::Unknown).then(|| fail.into()),
        },
        Message::TranslationFailed(fail) => TranscriptMessage::TranslationFailed {
            message: message_for(SubtitleNotice::TranslationFailed(fail)),
        },
    }
}

fn snapshot(model: &TranscriptPanel, spoken: Option<String>, casting: bool) -> TranscriptSnapshot {
    let rect = |r: lanterna_core::controls::Rect| LayoutRect::from(r);
    let rows = model.described_lines(MARGIN).into_iter();
    let rows = rows.filter_map(|index| {
        let line = model.line(index)?;
        Some(TranscriptRow {
            index: index as u32,
            time: format_clock(line.start),
            text: line.text.clone(),
            translation: line
                .translation
                .clone()
                .filter(|_| model.translations_shown()),
            current: model.current() == Some(index),
            frame: rect(model.line_rect(index)),
            time_frame: rect(model.time_rect(index)),
            text_frame: rect(model.text_rect(index)),
            translation_frame: model.translation_rect(index).map(rect),
        })
    });
    let buttons = model.buttons().filter_map(|part| {
        let off_for_the_tv =
            matches!(part, Part::Translate | Part::Language) && !model.enabled(part) && casting;
        Some(TranscriptButton {
            part: part.into(),
            frame: rect(model.part_rect(part)?),
            title: by_id(model.label(part)?.id),
            enabled: model.enabled(part),
            on: part == Part::ShowTranslations && model.translations_shown(),
            why_off: off_for_the_tv.then(|| by_id("transcript_casting")),
        })
    });
    let now = Instant::now();
    TranscriptSnapshot {
        list: rect(model.list_rect()),
        rows: rows.collect(),
        lines: model.len() as u32,
        buttons: buttons.collect(),
        note: model.message().map(|(message, frame)| TranscriptNote {
            message: words(message),
            frame: rect(frame),
        }),
        thumb: model.thumb().map(rect),
        hot: model.hot.map(Into::into),
        pressed: model.pressed.map(Into::into),
        focus: model.focus_visible.then(|| model.focus.into()),
        spoken,
        tick_after: model.needs_tick().then(|| {
            model
                .next_tick()
                .map_or(1.0, |at| at.saturating_duration_since(now).as_secs_f64())
        }),
    }
}

// ----- what Swift asks

#[uniffi::export]
impl SpeechController {
    /// The window opened the panel, `width` x `height`. It shows nothing before the first
    /// `transcript_refresh`.
    pub fn transcript_open(&self, width: f64, height: f64) {
        let model = TranscriptPanel::new(width as f32, height as f32);
        *lock(&self.shared.panel) = Some(Panel {
            model,
            file: lock(&self.shared.state).transcript.files,
            said: None,
        });
    }

    pub fn transcript_close(&self) {
        *lock(&self.shared.panel) = None;
    }

    /// What there is to draw, as the panel has it.
    pub fn transcript_snapshot(&self) -> Option<TranscriptSnapshot> {
        let spoken = self.shared.host.settings().speech_language;
        let casting = self.shared.host.cast_active();
        let panel = lock(&self.shared.panel);
        Some(snapshot(&panel.as_ref()?.model, spoken, casting))
    }

    /// The controller has something new: gives it to the panel. The answer is the state message to tell a
    /// screen reader, when there is a new one.
    pub fn transcript_refresh(&self, measurer: Arc<dyn TextMeasurer>) -> Option<TranscriptMessage> {
        let mut held = lock(&self.shared.panel);
        let panel = held.as_mut()?;
        {
            let state = lock(&self.shared.state);
            if panel.file != state.transcript.files {
                panel.file = state.transcript.files;
                panel.model.new_file();
            }
            let view = View::of(&state.transcript.controller);
            panel
                .model
                .update(view, Instant::now(), &mut measuring(&measurer));
        }
        let now = panel.model.message().map(|(message, _)| message);
        let (say, said) = worth_saying(panel.said, now);
        panel.said = said;
        say.map(words)
    }

    /// The panel changed size, or (`fonts`) what its text is measured with.
    pub fn transcript_resize(
        &self,
        width: f64,
        height: f64,
        fonts: bool,
        measurer: Arc<dyn TextMeasurer>,
    ) {
        if let Some(panel) = lock(&self.shared.panel).as_mut() {
            let measure = &mut measuring(&measurer);
            panel.model.set_size(width as f32, height as f32, measure);
            if fonts {
                panel.model.forget_heights(measure);
            }
        }
    }

    /// The pointer is at `x`, `y`, or left the panel (`None`). Answers what it rests on.
    pub fn transcript_hover(&self, at: Option<LayoutPoint>) -> Option<TranscriptPart> {
        let mut panel = lock(&self.shared.panel);
        let model = &mut panel.as_mut()?.model;
        model.hot = at.and_then(|p| model.hit(p.x as f32, p.y as f32));
        model.hot.map(Into::into)
    }

    /// A press on the panel.
    pub fn transcript_press(&self, x: f64, y: f64) {
        if let Some(panel) = lock(&self.shared.panel).as_mut() {
            panel.model.pressed = panel.model.hit(x as f32, y as f32);
        }
    }

    /// The end of a press: a click when it ends where it began.
    pub fn transcript_release(&self, x: f64, y: f64) -> TranscriptCommand {
        let part = {
            let mut panel = lock(&self.shared.panel);
            let Some(model) = panel.as_mut().map(|p| &mut p.model) else {
                return TranscriptCommand::Nothing;
            };
            let pressed = model.pressed.take();
            pressed.filter(|part| model.hit(x as f32, y as f32) == Some(*part))
        };
        match part {
            Some(part) => self.transcript_click(part.into()),
            None => TranscriptCommand::Nothing,
        }
    }

    /// A click on `part`, also the press of a screen reader.
    pub fn transcript_click(&self, part: TranscriptPart) -> TranscriptCommand {
        let outcome = match lock(&self.shared.panel).as_mut() {
            Some(panel) => panel.model.click(part.into()),
            None => Outcome::None,
        };
        self.transcript_outcome(outcome)
    }

    /// Moves the list `by` points, positive down.
    pub fn transcript_scroll(&self, by: f64, measurer: Arc<dyn TextMeasurer>) {
        if let Some(panel) = lock(&self.shared.panel).as_mut() {
            let measure = &mut measuring(&measurer);
            panel.model.scroll_by(by as f32, Instant::now(), measure);
        }
    }

    /// A key while the panel shows its focus ring.
    pub fn transcript_key(
        &self,
        key: TranscriptKey,
        measurer: Arc<dyn TextMeasurer>,
    ) -> TranscriptKeyResult {
        let key = match key {
            TranscriptKey::Up => PanelKey::Line(-1),
            TranscriptKey::Down => PanelKey::Line(1),
            TranscriptKey::PageUp => PanelKey::Page(-1),
            TranscriptKey::PageDown => PanelKey::Page(1),
            TranscriptKey::Home => PanelKey::Home,
            TranscriptKey::End => PanelKey::End,
            TranscriptKey::Activate => PanelKey::Activate,
            TranscriptKey::Escape => PanelKey::Escape,
            TranscriptKey::Tab { backwards } => PanelKey::Tab { backwards },
        };
        let mut result = TranscriptKeyResult {
            command: TranscriptCommand::Nothing,
            leaves: false,
        };
        let outcome = {
            let mut panel = lock(&self.shared.panel);
            let Some(model) = panel.as_mut().map(|p| &mut p.model) else {
                return result;
            };
            if let PanelKey::Tab { backwards } = key
                && model.tab_leaves(backwards)
            {
                result.leaves = true;
                return result;
            }
            model.key(key, &mut measuring(&measurer))
        };
        result.command = self.transcript_outcome(outcome);
        result
    }

    /// Tab comes into the panel from the window. False when it has no stop to give.
    pub fn transcript_enter(&self, backwards: bool, measurer: Arc<dyn TextMeasurer>) -> bool {
        let mut panel = lock(&self.shared.panel);
        let Some(model) = panel.as_mut().map(|p| &mut p.model) else {
            return false;
        };
        // It comes in from outside, at the end it comes from, whatever had the focus before.
        model.focus_visible = false;
        let key = PanelKey::Tab { backwards };
        model.key(key, &mut measuring(&measurer));
        model.focus_visible
    }

    /// Puts the keyboard on `part`, for a screen reader.
    pub fn transcript_focus(&self, part: TranscriptPart, measurer: Arc<dyn TextMeasurer>) {
        if let Some(panel) = lock(&self.shared.panel).as_mut() {
            let measure = &mut measuring(&measurer);
            panel.model.focus_part(part.into(), measure);
        }
    }

    /// The keyboard is elsewhere: the ring goes.
    pub fn transcript_blur(&self) {
        if let Some(panel) = lock(&self.shared.panel).as_mut() {
            panel.model.focus_visible = false;
        }
    }

    /// The time `tick_after` asked for has come. True when the panel looks different.
    pub fn transcript_tick(&self, measurer: Arc<dyn TextMeasurer>) -> bool {
        lock(&self.shared.panel)
            .as_mut()
            .is_some_and(|panel| panel.model.tick(Instant::now(), &mut measuring(&measurer)))
    }

    /// Shows what Copy or Save came to, and answers its words: to announce, or for the message over the
    /// player when the panel is closed (`false`).
    pub fn transcript_notice(
        &self,
        notice: TranscriptNotice,
        measurer: Arc<dyn TextMeasurer>,
    ) -> TranscriptNoticeText {
        let id = NOTICES[notice as usize];
        let notice = Notice::from(notice);
        let shown = lock(&self.shared.panel)
            .as_mut()
            .map(|panel| {
                let measure = &mut measuring(&measurer);
                panel.model.show_notice(notice, Instant::now(), measure);
            })
            .is_some();
        TranscriptNoticeText {
            text: by_id(id),
            shown,
        }
    }

    /// The languages of the "Translate…" button, with the one of last time checked and the audio's own off.
    pub fn transcript_language_menu(&self) -> Vec<MenuEntry> {
        let (target, audio) = self.transcript_languages();
        menu::transcript_language_entries(&target, audio.as_deref())
    }

    /// The language to translate the transcript into, as chosen from the menu.
    pub fn transcript_translate(&self, code: String) {
        self.shared.ask_transcript(Input::Translate(code));
    }

    /// The offer of the save dialog, which keeps what the panel has now; `None` while there is nothing to
    /// save or a dialog is open. `transcript_save_finish` follows.
    pub fn transcript_save_begin(&self) -> Option<TranscriptSaveOffer> {
        let mut saving = lock(&self.shared.saving);
        let state = lock(&self.shared.state);
        let transcript = &state.transcript;
        let loaded = transcript.loaded.as_ref()?;
        if saving.is_some() || !transcript.controller.can_save() {
            return None;
        }
        *saving = Some(Saving {
            lines: transcript.controller.lines().to_vec(),
            translations: transcript.controller.shows_translations(),
        });
        let media = Path::new(&loaded.media.path);
        Some(TranscriptSaveOffer {
            folder: media
                .parent()
                .filter(|folder| !folder.as_os_str().is_empty())
                .map(|folder| folder.to_string_lossy().into_owned()),
            name: suggested_name(media, Format::Txt),
        })
    }

    /// Writes the text to `path`, in the format its extension says; `None` when the dialog was cancelled.
    /// A file that is there is replaced only once the new one is whole.
    pub fn transcript_save_finish(&self, path: Option<String>) -> Option<TranscriptNotice> {
        let saving = lock(&self.shared.saving).take()?;
        let path = PathBuf::from(path?);
        let written = save::save(&path, &saving.lines, saving.translations)
            .inspect_err(|e| log::warn!("cannot save the transcript: {e}"));
        Some(match written {
            Ok(()) => TranscriptNotice::Saved,
            Err(_) => TranscriptNotice::SaveFailed,
        })
    }

    /// Where the TV plays, while casting; the player's own position comes with `state_changed`.
    pub fn transcript_position(&self, position: f64) {
        self.shared.tell_transcript(Input::Playback { position });
    }
}

impl SpeechController {
    fn transcript_outcome(&self, outcome: Outcome) -> TranscriptCommand {
        let frame = |part| {
            let panel = lock(&self.shared.panel);
            let rect = panel.as_ref().and_then(|p| p.model.part_rect(part));
            rect.map(LayoutRect::from).unwrap_or(LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            })
        };
        let part = match outcome {
            Outcome::None => return TranscriptCommand::Nothing,
            Outcome::Close => return TranscriptCommand::Close,
            Outcome::Seek(seconds) => return TranscriptCommand::Seek { seconds },
            Outcome::Do(part) => part,
        };
        match part {
            Part::Start => self.shared.ask_transcript(Input::Start),
            Part::Stop => self.shared.ask_transcript(Input::Stop),
            Part::StopTranslation => self.shared.ask_transcript(Input::StopTranslation),
            Part::ShowTranslations => {
                let state = lock(&self.shared.state);
                let show = !state.transcript.controller.shows_translations();
                drop(state);
                self.shared.ask_transcript(Input::ShowTranslations(show));
            }
            Part::Translate => {
                return TranscriptCommand::TranslateMenu { frame: frame(part) };
            }
            Part::Language => {
                return TranscriptCommand::LanguageMenu { frame: frame(part) };
            }
            Part::Copy => {
                let state = lock(&self.shared.state);
                let controller = &state.transcript.controller;
                return TranscriptCommand::Copy {
                    text: to_txt(controller.lines(), controller.shows_translations()),
                };
            }
            Part::Save => return TranscriptCommand::Save,
            Part::Line(_) => {}
        }
        TranscriptCommand::Nothing
    }

    /// The code and the language of the audio, for the menu of the languages to translate into.
    fn transcript_languages(&self) -> (String, Option<String>) {
        let state = lock(&self.shared.state);
        let controller = &state.transcript.controller;
        (
            controller.target(),
            controller.audio_language().map(str::to_string),
        )
    }

    /// What `loaded` says, as the transcript takes it.
    pub(crate) fn transcript_media(&self, media: &crate::speech_ctl::SpeechMedia) -> Loaded {
        let tracks: Vec<lanterna_core::Track> = media
            .tracks
            .iter()
            .map(crate::speech_ctl::lc_track)
            .collect();
        let audio = self.shared.player.state().audio_track;
        Loaded {
            media: Media {
                path: media.path.clone(),
                duration: media.duration,
                local: logic::is_local_file(&media.path),
                transcript: media.transcript,
                audio_index: lanterna_core::subtitles::source::audio_stream_index(&tracks, audio),
            },
            tracks,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LayoutPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TranscriptNoticeText {
    pub text: String,
    /// The panel shows it.
    pub shown: bool,
}

#[cfg(test)]
mod tests;
