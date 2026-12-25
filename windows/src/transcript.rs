//! The transcript of an audio file on Windows. What to do is decided by
//! [`lanterna_core::transcript::controller`] and what the panel under the compact player shows by
//! [`lanterna_core::panels::transcript`]: this file tells the controller what happens, carries out
//! what it asks for on the runner it shares with the subtitles, and keeps the panel up to date.
//! [`ui`] holds the panel in the compositor, [`draw`] paints it, [`input`] takes the pointer, the
//! keys and its timers, [`save`] the clipboard and the file.

mod draw;
mod input;
mod save;
mod ui;

use std::time::Instant;

use lanterna_core::panels::transcript::{Message, Notice, Outcome, Part, View};
use lanterna_core::settings::Settings;
use lanterna_core::speech::run::SpeechEvent;
use lanterna_core::subtitles::controller::{Change, Notice as SubtitleNotice};
use lanterna_core::subtitles::source::audio_stream_index;
use lanterna_core::transcript;
use lanterna_core::transcript::controller::{Action, Controller, Input, Media};
use lanterna_core::{MediaInfo, MediaProfile, SeekPrecision};

use crate::app::{App, Drag};
use crate::controls::osd::Osd;
use crate::draw::widgets::WidgetId;
use crate::menus::menu::MenuKind;
use crate::speech::logic;
use crate::speech::speech_ui::words;
use crate::strings;

pub(crate) use draw::draw;
pub(crate) use input::Tip;
#[cfg(test)]
pub(crate) use ui::Words;
#[cfg(not(test))]
use ui::Words;
pub(crate) use ui::{TranscriptView, message_text};

/// How many lines beyond the visible ones a screen reader is told of.
pub(crate) const DESCRIBED_MARGIN: usize = 8;

pub(crate) struct TranscriptUi {
    controller: Controller,
    /// What the subtitle controller was last told of this one (`busy`).
    pub(crate) reported_busy: bool,
    /// What this one was last told of the subtitle controller (`deleting`).
    pub(crate) reported_deleting: bool,
    /// The loaded file and the number of its load.
    media: Option<(u64, Media)>,
    loads: Loads,
    /// The last state message a screen reader was told of.
    said: Option<Message>,
    /// What the screen reader was last told the panel holds.
    shape: Option<Shape>,
    /// What the pointer rests on, and whether its tooltip is due.
    pub(crate) tip: Option<(Tip, bool)>,
    /// The save dialog is open.
    saving: bool,
    /// A menu of the panel is on screen.
    pub(crate) menu_open: bool,
}

/// What exists in the panel: a change of it is a change of the accessibility tree.
#[derive(PartialEq)]
struct Shape {
    lines: Vec<usize>,
    buttons: Vec<Part>,
    message: bool,
}

impl TranscriptUi {
    pub(crate) fn new() -> TranscriptUi {
        TranscriptUi {
            controller: Controller::new(true),
            reported_busy: false,
            reported_deleting: false,
            media: None,
            loads: Loads::default(),
            said: None,
            shape: None,
            tip: None,
            saving: false,
            menu_open: false,
        }
    }

    pub(crate) fn controller(&self) -> &Controller {
        &self.controller
    }

    pub(crate) fn busy(&self) -> bool {
        self.controller.busy()
    }

    /// A question about the open file waits for its answer.
    pub(crate) fn asks(&self) -> bool {
        self.controller.asks()
    }
}

/// The load the controller counts by, as it was last told, and whether another file is being
/// opened.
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

    /// The number to tell the loaded file again with, for the controller to take it as the same
    /// one; `None` while another file is being opened.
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

/// Writes the language chosen among `actions` into the settings; true when there was one. It comes
/// before anything else of them: the next `Surroundings` of the controller must carry it, or the
/// old language comes back and drops the translation just asked for.
fn keep_language(settings: &mut Settings, actions: &[Action]) -> bool {
    let mut kept = false;
    for action in actions {
        if let Action::KeepTranscriptLanguage(code) = action {
            settings.transcript_language = Some(code.clone());
            kept = true;
        }
    }
    kept
}

/// The ids of what Copy and Save came to: they are announced when they show, not as states.
const NOTICES: [&str; 4] = [
    "transcript_copied",
    "transcript_copy_failed",
    "transcript_saved",
    "transcript_save_failed",
];

/// What to tell a screen reader when the panel says `now` and it was last told `said`: the message
/// to announce and what it has been told then. A percent that moves is the same message.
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

impl App {
    // ------------------------------------------------------------------ what happens

    pub(crate) fn transcript_tell(&mut self, input: Input<'_>) {
        if self.transcript.loads.told(&input) {
            // What was to be chosen there was for the file before.
            self.close_panel_menu();
        }
        let actions = self.transcript.controller.on(input);
        self.transcript_do(actions);
    }

    /// The settings, the cast or the deletion of the models changed.
    pub(crate) fn transcript_surroundings(&mut self) {
        let casting = self.cast_active();
        let deleting = self.speech.deleting();
        self.transcript.reported_deleting = deleting;
        let actions = self.transcript.controller.on(Input::Surroundings {
            settings: &self.settings,
            interface: strings::language().code(),
            casting,
            models_deleting: deleting,
        });
        self.transcript_do(actions);
    }

    pub(crate) fn transcript_loaded(&mut self, file: u64, info: &MediaInfo) {
        let media = Media {
            path: info.path.clone(),
            duration: info.duration,
            local: logic::is_local_file(&info.path),
            transcript: MediaProfile::for_info(info).transcript,
            audio_index: audio_stream_index(&info.tracks, self.st.audio_track),
        };
        if let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut()) {
            view.model.new_file();
        }
        self.transcript.media = Some((file, media.clone()));
        self.transcript_tell(Input::Loaded { file, media });
        // Also when the controller sees nothing new: the panel forgot the lines.
        self.transcript_refresh();
    }

    pub(crate) fn transcript_closed(&mut self, file: u64) {
        self.transcript.media = None;
        if let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut()) {
            view.model.new_file();
        }
        self.transcript_tell(Input::Closed { file });
        self.transcript_refresh();
    }

    /// With every report of the player: the position, the audio stream and a length that became
    /// known.
    pub(crate) fn transcript_state(&mut self) {
        let duration = self.playback_view().duration;
        let again = self.transcript.loads.again();
        if let Some((file, media)) = &mut self.transcript.media {
            let stream = self
                .info
                .as_ref()
                .filter(|info| info.path == media.path)
                .and_then(|info| audio_stream_index(&info.tracks, self.st.audio_track));
            let same_path = self.st.path.as_ref() == Some(&media.path);
            match news(media, duration, same_path, stream, again) {
                Some(News::Length(number)) => {
                    media.duration = duration;
                    media.audio_index = stream.or(media.audio_index);
                    *file = number;
                    let media = media.clone();
                    self.transcript_tell(Input::Loaded {
                        file: number,
                        media,
                    });
                }
                Some(News::Stream(stream)) => {
                    media.audio_index = Some(stream);
                    self.transcript_tell(Input::AudioStream(Some(stream)));
                }
                None => {}
            }
        }
        self.transcript_position();
    }

    /// Where playback is, here or on the TV. The controller asks for nothing while the current
    /// line stays.
    pub(crate) fn transcript_position(&mut self) {
        let position = self.playback_view().position;
        self.transcript_tell(Input::Playback { position });
    }

    pub(crate) fn transcript_event(&mut self, event: SpeechEvent) {
        self.transcript_surroundings();
        self.transcript_tell(Input::Event(event));
    }

    // ------------------------------------------------------------------ what is to be done

    fn transcript_do(&mut self, actions: Vec<Action>) {
        let mut changed = false;
        let kept = keep_language(&mut self.settings, &actions);
        for action in actions {
            match action {
                Action::Recognise(request) => self
                    .speech
                    .runner()
                    .recognise(request, transcript::caller()),
                Action::Translate(request) => self
                    .speech
                    .runner()
                    .translate(request, transcript::caller()),
                Action::StopRecognition => self.speech.runner().stop_recognition(),
                Action::StopTranslation => self.speech.runner().stop_translation(),
                Action::LookUp(lookup) => self.speech.runner().look_up(lookup),
                Action::LookUpTranslation(lookup) => {
                    self.speech.runner().look_up_translation(lookup);
                }
                Action::ReadCues { request, srt } => self.speech.runner().read_cues(request, srt),
                // The threads show their questions themselves: a dialog runs on the thread that asks.
                Action::Ask(question) => question.answer(false),
                Action::Announce(id) => self.uia_announce(&message_text(Message::Text(id))),
                Action::KeepTranscriptLanguage(_) => {}
                Action::KeepTurboSpeed(rtf) => {
                    Change::TurboSpeed(rtf).apply(&mut self.settings);
                    self.commit_settings(true);
                }
                Action::KeepCpuCheck(check) => {
                    Change::CpuCheck(check).apply(&mut self.settings);
                    self.commit_settings(true);
                }
                Action::ModelsBusy => self.osd(words::notice(SubtitleNotice::ModelsBusy)),
                Action::Changed => changed = true,
            }
        }
        if kept {
            self.commit_settings(true);
        }
        if changed {
            self.transcript_refresh();
        }
        if self.transcript.busy() != self.transcript.reported_busy {
            self.subtitle_surroundings();
        }
    }

    // ------------------------------------------------------------------ what the panel shows

    /// Gives the panel, when the window has it open, what the controller has now.
    pub(crate) fn transcript_refresh(&mut self) {
        let casting = self.cast_active();
        let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut()) else {
            return;
        };
        let words = Words {
            spoken: self.settings.speech_language.clone(),
            casting,
        };
        view.update(View::of(&self.transcript.controller), words, Instant::now());
        self.transcript_changed();
    }

    /// The panel looks different: say what is new, keep its timer and draw.
    pub(crate) fn transcript_changed(&mut self) {
        let Some(view) = self.ui.as_ref().and_then(|u| u.transcript.as_ref()) else {
            return;
        };
        view.dirty.set(true);
        let model = &view.model;
        let now = model.message().map(|(message, _)| message);
        let shape = Shape {
            lines: model.described_lines(DESCRIBED_MARGIN),
            buttons: model.buttons().collect(),
            message: now.is_some(),
        };
        let (say, said) = worth_saying(self.transcript.said, now);
        self.transcript.said = said;
        if let Some(message) = say {
            self.uia_announce(&message_text(message));
        }
        if self.transcript.shape.as_ref() != Some(&shape) {
            self.transcript.shape = Some(shape);
            crate::a11y::uia::raise_transcript_changed(self.hwnd);
        }
        self.transcript_timer();
        // Under a pointer at rest there may be another line now, or no button any more.
        if self.mouse_inside
            && !self.overlay_hides_bar()
            && self.drag == Drag::None
            && self.pressed.is_none()
        {
            self.transcript_hover(Some(self.mouse));
        }
        self.update_tooltip();
        self.flush();
    }

    /// The window opened or closed the panel.
    pub(crate) fn transcript_panel_toggled(&mut self) {
        self.transcript.said = None;
        self.transcript.shape = None;
        self.transcript.tip = None;
        if self.win.panel_height.is_some() {
            self.transcript_refresh();
        } else {
            self.transcript_timer();
            self.update_tooltip();
        }
        crate::a11y::uia::raise_root_structure_changed(self.hwnd);
    }

    fn transcript_notice(&mut self, notice: Notice) {
        let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut()) else {
            // The panel was closed meanwhile: the pill over the player says it.
            let text = message_text(Message::Text(notice_id(notice)));
            self.osd(Osd::Message(text));
            self.flush();
            return;
        };
        view.measured(|model, measure| model.show_notice(notice, Instant::now(), measure));
        self.uia_announce(&message_text(Message::Text(notice_id(notice))));
        self.transcript_changed();
    }

    // ------------------------------------------------------------------ what the user asks

    pub(crate) fn transcript_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Seek(seconds) => {
                self.seek_to(seconds, SeekPrecision::Exact);
            }
            Outcome::Close => {
                // The keyboard goes back to the button that opens the panel.
                let had_keys = self.transcript_has_keys();
                self.close_audio_panel();
                if had_keys && self.is_widget_activatable(WidgetId::Transcript) {
                    self.set_focus(Some(WidgetId::Transcript));
                }
            }
            Outcome::Do(part) => match part {
                Part::Start => self.transcript_ask(Input::Start),
                Part::Stop => self.transcript_ask(Input::Stop),
                Part::Translate => self.request_panel_menu(part, MenuKind::TranscriptLanguage),
                Part::StopTranslation => self.transcript_ask(Input::StopTranslation),
                Part::ShowTranslations => {
                    let show = !self.transcript.controller.shows_translations();
                    self.transcript_ask(Input::ShowTranslations(show));
                }
                Part::Language => self.request_panel_menu(part, MenuKind::SpokenLanguage),
                Part::Copy => self.transcript_copy(),
                Part::Save => self.transcript_save(),
                Part::Line(_) => {}
            },
        }
    }

    /// What the user asks is judged by the surroundings of now.
    pub(crate) fn transcript_ask(&mut self, input: Input<'_>) {
        self.transcript_surroundings();
        self.transcript_tell(input);
    }
}

fn notice_id(notice: Notice) -> &'static str {
    match notice {
        Notice::Copied => NOTICES[0],
        Notice::CopyFailed => NOTICES[1],
        Notice::Saved => NOTICES[2],
        Notice::SaveFailed => NOTICES[3],
    }
}

#[cfg(test)]
mod tests;
