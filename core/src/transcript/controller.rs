//! The transcript of the open audio file as a state machine: what the playback, the user and the
//! worker threads report goes in as an [`Input`], what is to be done comes out as [`Action`]s. It has
//! no lock, no thread and calls nobody, so every application drives the same one from its own main
//! loop, and the order of events can be replayed in a test.
//!
//! The application carries the runs out with a [`crate::speech::runner::Runner`] and
//! [`super::caller`], keeps the settings it is told to keep, and draws what the read-only methods
//! say whenever it gets [`Action::Changed`].
//!
//! Nothing starts by itself: a file is only looked up in the cache; recognition and translation wait
//! for the user.
//!
//! The text of one audio stream in one spoken language is an entry: what is kept of it is dropped
//! with the file, the stream or the language. This file has the entry, its recognition and what is
//! drawn; `translation.rs` the translation of the entry.

mod translation;
mod types;

use std::path::PathBuf;

pub use types::*;

use crate::settings::Settings;
use crate::speech::catalog::CpuCheck;
use crate::speech::events::question_open;
use crate::speech::follow::Follow;
use crate::speech::lang;
use crate::speech::request::RecognitionRequest;
use crate::speech::run::{
    Fail, Lookup, Outcome, Phase, SpeechEvent, models_busy, restarts_percent, rounded_speed,
};
use crate::speech::source::translation_target;
use crate::speech::srt::Cue;
use crate::transcript::lines::{Line, join, line_at};
use translation::{Run as TranslationRun, Translated};

/// The longest line asked of the recognizer, so that a phrase stays whole.
pub const MAX_LINE: u32 = 400;

/// A saved text as far as it has been read.
#[derive(Debug, Default)]
struct Text {
    srt: Option<PathBuf>,
    cues: Vec<Cue>,
    /// The number of the read the lines came from.
    read: u64,
    /// The read not answered yet, when it is the last one asked for.
    asked: Option<u64>,
}

impl Text {
    /// Nothing is held yet and the answer of the last read is not here.
    fn unread(&self) -> bool {
        self.cues.is_empty() && self.asked.is_some()
    }

    /// The saved file gave no line: every read is answered and nothing is held.
    fn lost(&self) -> bool {
        self.srt.is_some() && self.cues.is_empty() && self.asked.is_none()
    }

    /// Takes the answer of the read `request`; false when it is older than the lines held, or says
    /// nothing (the file could not be read).
    fn take(&mut self, request: u64, srt: &PathBuf, cues: &mut Vec<Cue>) -> bool {
        if self.asked == Some(request) {
            self.asked = None;
        }
        let newer = self.srt.as_ref() == Some(srt) && request > self.read && !cues.is_empty();
        if newer {
            self.read = request;
            self.cues = std::mem::take(cues);
        }
        newer
    }

    /// The cache entry of the text: its file name without the extension.
    fn key(&self) -> Option<String> {
        let stem = self.srt.as_ref()?.file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    }
}

/// What is known of the text of the entry.
#[derive(Debug, Default)]
struct Entry {
    text: Text,
    /// The language heard.
    language: Option<String>,
    /// How much of the file is done.
    percent: u8,
    complete: bool,
    failed: Option<Fail>,
}

/// A recognition in progress.
#[derive(Debug)]
struct Recognition {
    session: u64,
    phase: Phase,
    percent: u8,
}

/// What is drawn besides the lines themselves, to tell when to draw again.
#[derive(Debug, PartialEq)]
struct Drawn {
    status: Status,
    translation: Translation,
    lines: u64,
    current: Option<usize>,
    shows: bool,
    can_save: bool,
    can_translate: bool,
    can_recognise: bool,
    target: String,
    spoken: Option<String>,
}

pub struct Controller {
    /// There is a recognition engine for this system.
    recognition: bool,
    settings: Settings,
    interface: String,
    casting: bool,
    models_deleting: bool,
    shutting_down: bool,
    /// The number of the file load that is current.
    file: u64,
    /// Another file is being opened: nothing begins.
    loading: bool,
    media: Option<Media>,
    position: f64,
    next_session: u64,
    /// Numbers the lookups of translations and the reads.
    next_request: u64,
    /// Reads asked for before this number were for another entry.
    first_read: u64,
    entry: Entry,
    run: Option<Recognition>,
    /// The saved text is to be looked for.
    look_up: bool,
    /// The lookup under way: the audio stream and the spoken language it was made for.
    looking_up: Option<(u32, Option<String>)>,
    translated: Translated,
    translating: Option<TranslationRun>,
    follow: Option<Follow>,
    show_translations: bool,
    session_check: Option<CpuCheck>,
    lines: Vec<Line>,
    /// Counts the changes of `lines`.
    lines_version: u64,
}

type Actions = Vec<Action>;

impl Controller {
    /// `recognition`: there is a recognition engine for this system.
    pub fn new(recognition: bool) -> Controller {
        Controller {
            recognition,
            settings: Settings::default(),
            interface: String::new(),
            casting: false,
            models_deleting: false,
            shutting_down: false,
            file: 0,
            loading: false,
            media: None,
            position: 0.0,
            next_session: FIRST_SESSION,
            next_request: FIRST_SESSION,
            first_read: FIRST_SESSION,
            entry: Entry::default(),
            run: None,
            look_up: false,
            looking_up: None,
            translated: Translated::default(),
            translating: None,
            follow: None,
            show_translations: true,
            session_check: None,
            lines: Vec::new(),
            lines_version: 0,
        }
    }

    /// Takes in what happened and says what to do about it.
    pub fn on(&mut self, input: Input<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.shutting_down {
            return actions;
        }
        let a = &mut actions;
        // It comes several times a second: only the current line can change.
        if let Input::Playback { position } = input {
            let before = self.current();
            if position.is_finite() {
                self.position = position;
            }
            if self.current() != before {
                a.push(Action::Changed);
            }
            return actions;
        }
        let before = self.drawn();
        match input {
            Input::Surroundings {
                settings,
                interface,
                casting,
                models_deleting,
            } => {
                self.models_deleting = models_deleting;
                self.surroundings(settings, interface, casting, a);
            }
            Input::Opening { file } => {
                self.file = file;
                self.loading = true;
                // The answer under way is for the load before and will not count.
                self.look_up |= self.looking_up.take().is_some();
            }
            Input::OpenRefused { loading } => self.loading &= loading,
            Input::Loaded { file, media } => self.loaded(file, media, a),
            Input::Closed { file } => self.closed(file, a),
            Input::AudioStream(stream) => self.audio_stream(stream, a),
            Input::Playback { .. } => {}
            Input::Start => self.start(a),
            Input::Stop => {
                // A wait for the audio to turn out to be in another language ends here; a
                // translation that caught up goes on with the next run.
                let same = |f: &Follow| self.same_language(&f.target);
                if self.follow.as_ref().is_some_and(same) {
                    self.follow = None;
                }
                self.stop_recognition(a);
            }
            Input::Translate(code) => self.translate(&code, a),
            Input::StopTranslation => {
                self.forget_asked();
                self.stop_translation(a);
            }
            Input::ShowTranslations(show) => self.show_translations = show,
            Input::Event(event) => self.event(event, a),
            Input::Shutdown => {
                self.stop_all(a);
                self.shutting_down = true;
                return actions;
            }
        }
        // Whatever changed may be what one of these waited for.
        self.forget_lost_text(a);
        self.forget_lost_translation();
        self.look_up_text(a);
        self.look_up_translation(a);
        self.start_wanted(a);
        if self.drawn() != before {
            a.push(Action::Changed);
        }
        actions
    }

    // ----- what is drawn

    pub fn status(&self) -> Status {
        if let Some(why) = self.unreadable() {
            return Status::Unavailable(why);
        }
        if let Some(run) = &self.run {
            return Status::Working {
                phase: run.phase,
                percent: run.percent,
            };
        }
        let entry = &self.entry;
        if entry.text.unread() {
            return Status::Reading;
        }
        if entry.complete {
            return match entry.text.srt {
                Some(_) => Status::Ready,
                None => Status::NoSpeech,
            };
        }
        if self.casting {
            Status::Unavailable(Unavailable::Casting)
        } else if !self.recognition {
            Status::Unavailable(Unavailable::NoEngine)
        } else if let Some(fail) = entry.failed {
            Status::Failed(fail)
        } else if entry.percent > 0 || entry.text.srt.is_some() {
            Status::Stopped {
                percent: entry.percent,
            }
        } else {
            Status::Empty
        }
    }

    /// The phrases, ordered by start, each with its translation.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The phrase at the playback position. Cheap: it is asked at each frame.
    pub fn current(&self) -> Option<usize> {
        line_at(&self.lines, self.position)
    }

    pub fn shows_translations(&self) -> bool {
        self.show_translations
    }

    /// The language of the audio, fixed by the user or heard, while it is known.
    pub fn audio_language(&self) -> Option<&str> {
        let fixed = self.settings.speech_language.as_deref();
        fixed.or(self.entry.language.as_deref())
    }

    /// The language the text is translated into: the one chosen for the transcripts, else the one the
    /// subtitles would be translated into.
    pub fn target(&self) -> String {
        let chosen = self.settings.transcript_language.as_deref();
        if let Some(chosen) = chosen.and_then(lang::transcript_target) {
            return chosen.to_string();
        }
        let default = translation_target(&self.settings.subtitle_languages, &self.interface);
        lang::transcript_target(&default).map_or(default, str::to_string)
    }

    /// A transcription could start: there is an engine, no TV plays and no file is being opened.
    pub fn can_recognise(&self) -> bool {
        self.recognition && !self.casting && !self.loading
    }

    /// There is some text and nothing is running.
    pub fn can_save(&self) -> bool {
        !self.lines.is_empty()
            && self.run.is_none()
            && self.translating.is_none()
            && !self.translated.wanted
    }

    /// The models are in use: they cannot be deleted, and no other feature may start a run by
    /// itself. A translation counts also while it waits for text: it goes on by itself, and a run
    /// started meanwhile would take its place.
    pub fn busy(&self) -> bool {
        self.translating.is_some() || models_busy(self.run.as_ref().map(|r| r.phase), None)
    }

    /// A question of a run waits for its answer: the next file does not start by itself over it.
    pub fn asks(&self) -> bool {
        question_open()
    }

    fn drawn(&self) -> Drawn {
        Drawn {
            status: self.status(),
            translation: self.translation(),
            lines: self.lines_version,
            current: self.current(),
            shows: self.show_translations,
            can_save: self.can_save(),
            can_translate: self.can_translate(),
            can_recognise: self.can_recognise(),
            target: self.target(),
            spoken: self.settings.speech_language.clone(),
        }
    }

    fn join_lines(&mut self) {
        let lines = join(&self.entry.text.cues, &self.translated.text.cues);
        if lines != self.lines {
            self.lines = lines;
            self.lines_version += 1;
        }
    }

    // ----- the surroundings and the file

    fn surroundings(
        &mut self,
        settings: &Settings,
        interface: &str,
        casting: bool,
        a: &mut Actions,
    ) {
        let cast_began = casting && !self.casting;
        let target = self.target();
        let spoken = self.settings.speech_language.clone();
        if self.settings != *settings {
            self.settings = settings.clone();
        }
        if self.interface != interface {
            self.interface = interface.to_string();
        }
        self.casting = casting;
        if cast_began {
            self.stop_all(a);
        }
        if self.settings.speech_language != spoken {
            self.new_entry(a);
        } else if self.target() != target {
            self.drop_translation(a);
        }
    }

    /// Why the file cannot be read for its speech, so that nothing is looked up either.
    fn unreadable(&self) -> Option<Unavailable> {
        let Some(media) = self.media.as_ref().filter(|m| m.transcript) else {
            return Some(Unavailable::NoAudio);
        };
        if !media.local {
            Some(Unavailable::NotLocal)
        } else if media.audio_index.is_none() {
            Some(Unavailable::NoAudio)
        } else if !(media.duration.is_finite() && media.duration > 0.0) {
            Some(Unavailable::UnknownLength)
        } else {
            None
        }
    }

    fn loaded(&mut self, file: u64, media: Media, a: &mut Actions) {
        let same_path = self.media.as_ref().is_some_and(|m| m.path == media.path);
        // The same load again: something about it got known.
        if file == self.file && !self.loading && same_path {
            let stream = media.audio_index;
            if let Some(known) = self.media.as_mut() {
                // A length that was known stays.
                let duration = match media.duration > 0.0 {
                    true => media.duration,
                    false => known.duration,
                };
                *known = Media {
                    audio_index: known.audio_index,
                    duration,
                    ..media
                };
            }
            self.audio_stream(stream, a);
            return;
        }
        self.file = file;
        self.loading = false;
        let follow = self.follow.take();
        self.new_entry(a);
        self.follow = follow.filter(|f| f.goes_on_with(Some(&media.path)));
        self.media = Some(media);
        self.position = 0.0;
    }

    fn closed(&mut self, file: u64, a: &mut Actions) {
        self.file = file;
        self.loading = false;
        self.new_entry(a);
        self.media = None;
        self.position = 0.0;
    }

    /// Another stream has an entry of its own. No stream of the file (none at all, or an external
    /// audio file) leaves the last one.
    fn audio_stream(&mut self, stream: Option<u32>, a: &mut Actions) {
        let (Some(stream), Some(media)) = (stream, self.media.as_mut()) else {
            return;
        };
        if media.audio_index.replace(stream) != Some(stream) {
            self.new_entry(a);
        }
    }

    /// Stops the runs and forgets the text: what comes next is another entry.
    fn new_entry(&mut self, a: &mut Actions) {
        self.stop_recognition(a);
        self.drop_translation(a);
        self.entry = Entry::default();
        self.first_read = self.next_request;
        self.looking_up = None;
        self.look_up = true;
        self.join_lines();
    }

    /// A saved text that gives no line counts as nothing saved, so that Start does the work again:
    /// a run that cannot read it either starts over. A run at work may still bring the lines.
    fn forget_lost_text(&mut self, a: &mut Actions) {
        if self.run.is_none() && self.entry.text.lost() {
            self.drop_translation(a);
            self.entry = Entry {
                failed: self.entry.failed,
                ..Entry::default()
            };
            self.join_lines();
        }
    }

    /// Looks for the text saved before, once it is known what to look for.
    fn look_up_text(&mut self, a: &mut Actions) {
        if !self.look_up || self.loading || self.unreadable().is_some() {
            return;
        }
        let Some((media, audio_index)) =
            self.media.as_ref().and_then(|m| Some((m, m.audio_index?)))
        else {
            return;
        };
        let spoken = self.settings.speech_language.clone();
        a.push(Action::LookUp(Lookup {
            path: media.path.clone(),
            duration: media.duration,
            file: self.file,
            audio_index,
            spoken: spoken.clone(),
            variant: None,
        }));
        self.look_up = false;
        self.looking_up = Some((audio_index, spoken));
    }

    // ----- the recognition

    fn start(&mut self, a: &mut Actions) {
        if self.run.is_some()
            || self.entry.complete
            || self.loading
            || self.casting
            || !self.recognition
            || self.unreadable().is_some()
        {
            return;
        }
        let Some((media, audio_index)) =
            self.media.as_ref().and_then(|m| Some((m, m.audio_index?)))
        else {
            return;
        };
        if self.models_deleting {
            a.push(Action::ModelsBusy);
            return;
        }
        let session = self.next_session;
        self.next_session += 1;
        a.push(Action::Recognise(RecognitionRequest {
            session,
            media: PathBuf::from(&media.path),
            duration: media.duration,
            audio_index,
            choice: self.settings.speech_model,
            turbo_rtf: self.settings.speech_turbo_rtf,
            language: self.settings.speech_language.clone(),
            max_line: Some(MAX_LINE),
            variant: None,
        }));
        self.entry.failed = None;
        self.run = Some(Recognition {
            session,
            phase: Phase::Preparing,
            percent: 0,
        });
    }

    fn stop_recognition(&mut self, a: &mut Actions) {
        if self.run.take().is_some() {
            a.push(Action::StopRecognition);
        }
    }

    fn stop_all(&mut self, a: &mut Actions) {
        self.stop_recognition(a);
        self.forget_asked();
        self.stop_translation(a);
    }

    // ----- what the threads say

    fn event(&mut self, event: SpeechEvent, a: &mut Actions) {
        let current = self.run.as_ref().map(|r| r.session);
        match event {
            SpeechEvent::Translate(event) => self.translate_event(event, a),
            SpeechEvent::Ask { session, question } => {
                let current = match question.translation {
                    true => self.translating.as_ref().map(|t| t.session),
                    false => current,
                };
                // A question that is dropped is answered with "no".
                if current == Some(session) {
                    a.push(Action::Ask(question));
                }
            }
            SpeechEvent::Cached {
                srt,
                language,
                file,
                audio_index,
                spoken,
                percent,
                complete,
            } => {
                let asked = (audio_index, spoken);
                if file != self.file || self.looking_up.take_if(|l| *l == asked).is_none() {
                    return;
                }
                // What a run said is saved, during it or at its end, is newer.
                if self.entry.complete || self.entry.percent > 0 || self.entry.text.srt.is_some() {
                    return;
                }
                self.entry.percent = percent;
                self.entry.complete = complete;
                self.entry.language = language;
                if let Some(srt) = srt {
                    self.entry.text.asked = Some(self.read(srt.clone(), a));
                    self.entry.text.srt = Some(srt);
                }
            }
            SpeechEvent::Cues {
                request,
                srt,
                mut cues,
            } => {
                if request >= self.first_read
                    && (self.entry.text.take(request, &srt, &mut cues)
                        || self.translated.text.take(request, &srt, &mut cues))
                {
                    self.join_lines();
                }
            }
            SpeechEvent::Phase { session, .. }
            | SpeechEvent::Progress { session, .. }
            | SpeechEvent::Track { session, .. }
            | SpeechEvent::Measured { session, .. }
            | SpeechEvent::Finished { session, .. }
                if current != Some(session) => {}
            SpeechEvent::Phase { phase, .. } => {
                if let Some(run) = self.run.as_mut() {
                    let generating = |p| matches!(p, Phase::Generating | Phase::Waiting);
                    if phase == Phase::Generating && !generating(run.phase) {
                        // The text goes on from what is done.
                        run.percent = self.entry.percent;
                    } else if restarts_percent(run.phase, phase, run.percent) {
                        run.percent = 0;
                    }
                    run.phase = phase;
                }
            }
            SpeechEvent::Progress { percent, .. } => {
                if let Some(run) = self.run.as_mut() {
                    run.percent = percent;
                    // The other percents are those of a download.
                    if matches!(run.phase, Phase::Generating | Phase::Waiting) {
                        self.entry.percent = percent;
                    }
                }
            }
            SpeechEvent::Track { srt, language, .. } => {
                self.entry.language = language;
                self.entry.text.asked = Some(self.read(srt.clone(), a));
                self.entry.text.srt = Some(srt);
                self.drop_needless_translation(a);
                self.text_grew(a);
            }
            SpeechEvent::Measured { rtf, .. } => {
                let speed = rounded_speed(rtf);
                if self.settings.speech_turbo_rtf != Some(speed) {
                    a.push(Action::KeepTurboSpeed(speed));
                }
            }
            SpeechEvent::Finished { outcome, .. } => {
                self.run = None;
                match outcome {
                    Outcome::Complete => {
                        self.entry.complete = true;
                        self.entry.percent = 100;
                        if self.entry.text.srt.is_some() {
                            a.push(Action::Announce("transcript_done"));
                        }
                        // No more text is coming: what was followed is brought to its end.
                        self.text_grew(a);
                    }
                    Outcome::Failed(fail) => self.entry.failed = Some(fail),
                    Outcome::Cancelled | Outcome::Declined => {}
                }
            }
            // Answers to what only the subtitles ask.
            SpeechEvent::TrackAdded { .. }
            | SpeechEvent::DeleteAnswer(_)
            | SpeechEvent::ModelsDeleted(_) => {}
        }
    }

    /// Asks for the lines of a saved text.
    fn read(&mut self, srt: PathBuf, a: &mut Actions) -> u64 {
        let request = self.request();
        a.push(Action::ReadCues { request, srt });
        request
    }

    fn request(&mut self) -> u64 {
        let request = self.next_request;
        self.next_request += 1;
        request
    }
}

#[cfg(test)]
mod tests;
