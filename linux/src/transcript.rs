//! The transcript of an audio file on Linux. What to do is decided by
//! [`lanterna_core::transcript::controller`] and what the panel under the compact player shows by
//! [`lanterna_core::panels::transcript`]: this file tells the controller what happens, carries out
//! what it asks for on the runner it shares with the subtitles, and keeps the panel up to date.
//! [`ui`] holds the panel and takes the pointer, the keys and its timers, [`draw`] paints it,
//! [`save`] the clipboard and the file.

mod draw;
mod save;
pub(crate) mod ui;

use std::rc::Rc;
use std::time::Instant;

use gtk::glib;
use gtk::prelude::*;
use lanterna_core::menu::{Entry, transcript_language_menu};
use lanterna_core::panels::transcript::{Message, Notice, Outcome, Part, View};
use lanterna_core::speech::run::SpeechEvent;
use lanterna_core::subtitles::controller::{Change, Notice as SubtitleNotice};
use lanterna_core::subtitles::source::audio_stream_index;
use lanterna_core::transcript;
use lanterna_core::transcript::controller::{Action, Controller, Input, Media};
use lanterna_core::transcript::shell::{self, Loads, News};
use lanterna_core::{MediaInfo, MediaProfile};

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::controls::notice::Severity;
use crate::input::text_of;
use crate::speech::logic;
use crate::{a11y, audio_mode, i18n, theme};

pub(crate) use draw::draw;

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
    /// What the pointer rests on, and the wait before its tooltip.
    pub(crate) tip: Option<ui::Tip>,
    pub(crate) tip_timer: Option<glib::SourceId>,
    /// The wait the panel asked for: a paused list or a notice.
    pub(crate) timer: Option<glib::SourceId>,
    /// The save dialog is open.
    saving: bool,
}

impl Default for TranscriptUi {
    fn default() -> TranscriptUi {
        TranscriptUi {
            controller: Controller::new(true),
            reported_busy: false,
            reported_deleting: false,
            media: None,
            loads: Loads::default(),
            said: None,
            tip: None,
            tip_timer: None,
            timer: None,
            saving: false,
        }
    }
}

impl TranscriptUi {
    pub(crate) fn busy(&self) -> bool {
        self.controller.busy()
    }

    /// A question about the open file waits for its answer.
    pub(crate) fn asks(&self) -> bool {
        self.controller.asks()
    }

    /// The languages the text can be translated into.
    fn language_menu(&self) -> Vec<Entry> {
        let target = self.controller.target();
        let audio = self.controller.audio_language();
        transcript_language_menu(&text_of, &target, audio)
    }
}

impl Inner {
    // ------------------------------------------------------------------ what happens

    pub(crate) fn install_transcript(self: &Rc<Self>) {
        self.transcript_surroundings();
    }

    pub(crate) fn transcript_tell(self: &Rc<Self>, input: Input<'_>) {
        let (another, actions) = {
            let mut t = self.transcript.borrow_mut();
            (t.loads.told(&input), t.controller.on(input))
        };
        if another {
            // What was to be chosen there was for the file before.
            self.close_panel_menu();
        }
        self.transcript_do(actions);
    }

    /// The settings, the cast or the deletion of the models changed.
    pub(crate) fn transcript_surroundings(self: &Rc<Self>) {
        let casting = self.cast_active();
        let deleting = self.speech.borrow().deleting();
        let settings = self.controller.settings();
        self.transcript.borrow_mut().reported_deleting = deleting;
        self.transcript_tell(Input::Surroundings {
            settings: &settings,
            interface: i18n::language().code(),
            casting,
            models_deleting: deleting,
        });
    }

    pub(crate) fn transcript_loaded(self: &Rc<Self>, file: u64, info: &MediaInfo) {
        let audio = self.controller.state().audio_track;
        let media = Media {
            path: info.path.clone(),
            duration: info.duration,
            local: logic::is_local_file(&info.path),
            transcript: MediaProfile::for_info(info).transcript,
            audio_index: audio_stream_index(&info.tracks, audio),
        };
        self.transcript_new_file();
        self.transcript.borrow_mut().media = Some((file, media.clone()));
        self.transcript_tell(Input::Loaded { file, media });
        // Also when the controller sees nothing new: the panel forgot the lines.
        self.transcript_refresh();
    }

    pub(crate) fn transcript_closed(self: &Rc<Self>, file: u64) {
        self.transcript.borrow_mut().media = None;
        self.transcript_new_file();
        self.transcript_tell(Input::Closed { file });
        self.transcript_refresh();
    }

    fn transcript_new_file(&self) {
        self.layer.with(|m| {
            if let Some(view) = m.transcript.as_mut() {
                view.model.new_file();
            }
        });
    }

    /// With every report of the player: the position, the audio stream and a length that became
    /// known.
    pub(crate) fn transcript_state(self: &Rc<Self>) {
        let duration = self.view_duration();
        let st = self.controller.state();
        let info = self.controller.media();
        let told = {
            let mut t = self.transcript.borrow_mut();
            let again = t.loads.again();
            t.media.as_mut().and_then(|(file, media)| {
                let stream = info
                    .as_ref()
                    .filter(|info| info.path == media.path)
                    .and_then(|info| audio_stream_index(&info.tracks, st.audio_track));
                let same_path = st.path.as_ref() == Some(&media.path);
                let news = shell::news(media, duration, same_path, stream, again)?;
                match news {
                    News::Length(number) => {
                        media.duration = duration;
                        media.audio_index = stream.or(media.audio_index);
                        *file = number;
                    }
                    News::Stream(stream) => media.audio_index = Some(stream),
                }
                Some((news, media.clone()))
            })
        };
        match told {
            Some((News::Length(file), media)) => {
                self.transcript_tell(Input::Loaded { file, media });
            }
            Some((News::Stream(stream), _)) => {
                self.transcript_tell(Input::AudioStream(Some(stream)));
            }
            None => {}
        }
        self.transcript_position();
    }

    /// Where playback is, here or on the TV. The controller asks for nothing while the current
    /// line stays.
    pub(crate) fn transcript_position(self: &Rc<Self>) {
        let position = self.watched_position();
        self.transcript_tell(Input::Playback { position });
    }

    pub(crate) fn transcript_event(self: &Rc<Self>, event: SpeechEvent) {
        self.transcript_surroundings();
        self.transcript_tell(Input::Event(event));
    }

    pub(crate) fn transcript_shutdown(self: &Rc<Self>) {
        self.transcript_tell(Input::Shutdown);
    }

    // ------------------------------------------------------------------ what is to be done

    fn transcript_do(self: &Rc<Self>, actions: Vec<Action>) {
        let mut changed = false;
        let mut settings = self.controller.settings();
        if shell::keep_language(&mut settings, &actions) {
            self.controller.update_settings(settings);
        }
        for action in actions {
            match action {
                Action::Recognise(request) => self
                    .speech
                    .borrow_mut()
                    .runner()
                    .recognise(request, transcript::caller()),
                Action::Translate(request) => self
                    .speech
                    .borrow_mut()
                    .runner()
                    .translate(request, transcript::caller()),
                Action::StopRecognition => self.speech.borrow_mut().runner().stop_recognition(),
                Action::StopTranslation => self.speech.borrow_mut().runner().stop_translation(),
                Action::LookUp(lookup) => self.speech.borrow_mut().runner().look_up(lookup),
                Action::LookUpTranslation(lookup) => {
                    self.speech
                        .borrow_mut()
                        .runner()
                        .look_up_translation(lookup);
                }
                Action::ReadCues { request, srt } => {
                    self.speech.borrow_mut().runner().read_cues(request, srt);
                }
                Action::Ask(question) => self.speech_ask(question),
                Action::Announce(id) => {
                    self.transcript_announce(&ui::message_text(Message::Text(id)));
                }
                Action::KeepTranscriptLanguage(_) => {}
                Action::KeepTurboSpeed(rtf) => self.transcript_keep(Change::TurboSpeed(rtf)),
                Action::KeepCpuCheck(check) => self.transcript_keep(Change::CpuCheck(check)),
                Action::ModelsBusy => self.speech_notice(SubtitleNotice::ModelsBusy),
                Action::Changed => changed = true,
            }
        }
        if changed {
            self.transcript_refresh();
        }
        let (busy, reported) = {
            let t = self.transcript.borrow();
            (t.busy(), t.reported_busy)
        };
        if busy != reported {
            self.subtitle_surroundings();
        }
    }

    fn transcript_keep(&self, change: Change) {
        let mut settings = self.controller.settings();
        change.apply(&mut settings);
        self.controller.update_settings(settings);
    }

    fn transcript_announce(&self, text: &str) {
        if let Some((say, priority)) = a11y::announcement(text, false) {
            self.layer.announce(&say, priority.gtk());
        }
    }

    // ------------------------------------------------------------------ what the panel shows

    /// Gives the panel, when the window has it open, what the controller has now.
    pub(crate) fn transcript_refresh(self: &Rc<Self>) {
        let words = ui::Words {
            spoken: self.controller.settings().speech_language,
            casting: self.cast_active(),
        };
        let updated = {
            let t = self.transcript.borrow();
            self.transcript_view(|view, measure| {
                view.words = words;
                view.model
                    .update(View::of(&t.controller), Instant::now(), measure);
            })
        };
        if updated.is_some() {
            self.transcript_changed();
        }
    }

    /// The panel looks different: say what is new, keep its timer and draw.
    pub(crate) fn transcript_changed(self: &Rc<Self>) {
        let Some(now) = self.layer.read(|m| {
            let view = m.transcript.as_ref()?;
            Some(view.model.message().map(|(message, _)| message))
        }) else {
            return;
        };
        let say = {
            let mut t = self.transcript.borrow_mut();
            let (say, said) = shell::worth_saying(t.said, now);
            t.said = said;
            say
        };
        if let Some(message) = say {
            self.transcript_announce(&ui::message_text(message));
        }
        self.transcript_timer();
        // Under a pointer at rest there may be another line now, or no button any more.
        let at_rest = {
            let s = self.s.borrow();
            s.mouse.filter(|_| {
                s.drag == crate::app::state::Drag::None && s.pressed.is_none() && !s.popover_open
            })
        };
        if let Some(at) = at_rest
            && !self.panel_open()
        {
            self.transcript_hover(Some(at));
        }
        self.layer.queue_draw();
    }

    /// Opens or closes the panel under the compact player: the bar button and the menu entry.
    pub(crate) fn toggle_transcript_panel(self: &Rc<Self>) {
        if audio_mode::audio_panel_open() {
            self.close_transcript_panel();
        } else {
            // Full screen and a maximized window take the new size when they end.
            self.set_transcript_panel(true);
        }
    }

    pub(crate) fn close_transcript_panel(self: &Rc<Self>) {
        self.set_transcript_panel(false);
    }

    fn set_transcript_panel(self: &Rc<Self>, open: bool) {
        if !audio_mode::set_audio_panel(open) {
            return;
        }
        self.close_panel_menu();
        self.transcript.borrow_mut().said = None;
        self.transcript_tip_clear();
        // The window takes its new height and the panel is made or dropped.
        self.audio_window_changed();
        self.transcript_timer();
        self.sync_bar();
        self.refresh_menu();
    }

    fn transcript_notice(self: &Rc<Self>, notice: Notice) {
        let text = ui::message_text(Message::Text(notice.id()));
        let shown = self.transcript_view(|view, measure| {
            view.model.show_notice(notice, Instant::now(), measure);
        });
        if shown.is_none() {
            // The panel was closed meanwhile: the pill over the player says it.
            match notice.severity() {
                Severity::Info => self.osd(move || text.clone(), theme::OSD_HOLD),
                _ => self.osd_error(move || text.clone()),
            }
            return;
        }
        self.transcript_announce(&text);
        self.transcript_changed();
    }

    // ------------------------------------------------------------------ what the user asks

    pub(crate) fn transcript_outcome(self: &Rc<Self>, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Seek(seconds) => self.transcript_seek(seconds),
            Outcome::Close => {
                // The keyboard goes back to the button that opens the panel.
                let had_keys = self.transcript_has_keys();
                self.close_transcript_panel();
                let button = self
                    .layer
                    .read(|m| m.bar.focus_order().contains(&WidgetId::Transcript));
                if had_keys && button {
                    self.focus_on(WidgetId::Transcript);
                }
            }
            Outcome::Do(part) => match part {
                Part::Start => self.transcript_ask(Input::Start),
                Part::Stop => self.transcript_ask(Input::Stop),
                Part::Translate | Part::Language => self.transcript_menu(part),
                Part::StopTranslation => self.transcript_ask(Input::StopTranslation),
                Part::ShowTranslations => {
                    let show = !self.transcript.borrow().controller.shows_translations();
                    self.transcript_ask(Input::ShowTranslations(show));
                }
                Part::Copy => self.transcript_copy(),
                Part::Save => self.transcript_save(),
                Part::Line(_) => {}
            },
        }
    }

    /// What the user asks is judged by the surroundings of now.
    pub(crate) fn transcript_ask(self: &Rc<Self>, input: Input<'_>) {
        self.transcript_surroundings();
        self.transcript_tell(input);
    }

    fn transcript_seek(self: &Rc<Self>, seconds: f64) {
        if !self.commands_work() {
            return;
        }
        if self.cast_active() {
            self.cast_seek_to(seconds);
        } else {
            self.controller.seek_exact(seconds);
            self.s.borrow_mut().seek_shown = Some((seconds, Instant::now()));
            self.sync_bar();
        }
    }
}
