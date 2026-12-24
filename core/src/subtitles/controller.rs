//! The generated and translated subtitles of one window, as a state machine: what the playback, the
//! user and the worker threads report goes in as an [`Input`], what is to be done comes out as
//! [`Action`]s. It has no lock, no thread and calls nobody, so every application drives the same one
//! from its own main loop, and the order of events can be replayed in a test.
//!
//! The application carries the actions out after it has let go of its own state: the ones that need no
//! window through [`super::driver::Driver`], the rest by itself. It owns the words, the dialogs and the
//! drawing.
//!
//! The rules, by file: this one has the file loads, the models and what the window shows;
//! `generation.rs` the generation run and how it follows the audio; `translation.rs` the translation run
//! and what goes on when the generated text grows; `automatic.rs` the offer and the option to translate by
//! itself; `swap.rs` the two tracks in the player.

use std::path::PathBuf;
use std::sync::Arc;

use super::source::{
    TranslateAvail, audio_stream_index, follows_audio, generated_source, has_audio, shows_cached,
    translate_avail,
};
use crate::settings::{Settings, SubtitleMode};
use crate::speech::catalog::CpuCheck;
use crate::speech::follow::Follow;
use crate::speech::model_policy::Hardware;
use crate::speech::request::{RecognitionRequest, TranslationLookup, TranslationRequest, Verdicts};
use crate::speech::run::{
    Lookup, Outcome, Phase, Source, SpeechEvent, TFail, TPhase, TranslateEvent, models_busy,
    restarts_percent, rounded_speed,
};
use crate::speech::source::translation_target;
use crate::{Track, TrackKind};
use automatic::Automatic;
use generation::Generation;
use swap::{Select, Swap, SwapFiles};
use translation::Translation;

mod automatic;
mod generation;
mod swap;
mod translation;
mod types;

pub use types::*;

/// Where a subtitle comes from. It survives the selection of a partly translated track.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shown {
    /// A track of the player.
    Track(i64),
    /// The generated text of this cache entry.
    Generated(String),
}

/// What the generated track is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Generated {
    /// The language heard. Each audio track (and each fixed language) has an entry of its own, so an
    /// entry not detected yet has none.
    language: Option<String>,
    stream: u32,
}

/// What the translated track is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Translated {
    target: String,
    original: Shown,
    /// The user asked for it, so no earlier choice speaks against showing it.
    by_hand: bool,
}

/// The deletion of the models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deleting {
    No,
    Asking,
    Running,
}

/// The playback, kept to see what changed.
#[derive(Debug, Default)]
struct Now {
    path: Option<String>,
    audio: Option<i64>,
    subtitle: Option<i64>,
    position: f64,
    /// It is the one of the loaded file: until the first report after a load it may still be the one
    /// of the file before, also when both have the same path.
    fresh: bool,
    /// The user picked a subtitle the player has not reported yet: what is known is the one left.
    choosing: bool,
}

pub struct Controller {
    abilities: Abilities,
    settings: Settings,
    interface: String,
    casting: bool,
    panel_open: bool,
    /// Another feature is using the models.
    models_in_use: bool,
    shutting_down: bool,
    /// The number of the file load that is current.
    file: u64,
    /// A file is being opened: no track is added and nothing begins by itself.
    loading: bool,
    media: Option<Media>,
    now: Now,
    next_session: u64,
    generation: Option<Generation>,
    generated: Swap<Generated>,
    /// The audio track last looked at, once the track list knows it.
    audio_seen: Option<i64>,
    /// The audio stream of the file last played: a change to another one is the viewer switching
    /// audio (an external audio file in between does not count).
    stream: Option<u32>,
    /// Generated subtitles from before are to be looked for once the audio is known.
    look_up: bool,
    /// The lookup under way: the audio stream and the spoken language it was made for.
    looking_up: Option<(u32, Option<String>)>,
    deleting: Deleting,
    translation: Option<Translation>,
    translated: Swap<Translated>,
    follow: Option<Follow>,
    auto: Automatic,
    hardware: Option<Arc<Hardware>>,
    hardware_definitive: bool,
    hardware_reading: bool,
    session_check: Option<CpuCheck>,
    working: bool,
}

type Actions = Vec<Action>;

impl Controller {
    pub fn new(abilities: Abilities) -> Controller {
        Controller {
            abilities,
            settings: Settings::default(),
            interface: String::new(),
            casting: false,
            panel_open: false,
            models_in_use: false,
            shutting_down: false,
            file: 0,
            loading: false,
            media: None,
            now: Now::default(),
            next_session: 1,
            generation: None,
            generated: Swap::default(),
            audio_seen: None,
            stream: None,
            look_up: false,
            looking_up: None,
            deleting: Deleting::No,
            translation: None,
            translated: Swap::default(),
            follow: None,
            auto: Automatic::default(),
            hardware: None,
            hardware_definitive: false,
            hardware_reading: false,
            session_check: None,
            working: false,
        }
    }

    /// Takes in what happened and says what to do about it.
    pub fn on(&mut self, input: Input) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.shutting_down {
            return actions;
        }
        let a = &mut actions;
        match input {
            Input::Playback(playback) => {
                self.now.position = playback.position;
                let look = self.auto.engine.may_be_back(playback.position);
                if !self.notices(&playback) {
                    if look {
                        self.check(a);
                    }
                    self.sync_working(a);
                    return actions;
                }
                self.now.fresh = true;
                self.now.choosing = false;
                self.now.path = playback.path.map(str::to_string);
                self.now.audio = playback.audio;
                self.now.subtitle = playback.subtitle;
            }
            Input::Surroundings(around) => {
                let was_casting = self.casting;
                if !self.take_in(&around) {
                    return actions;
                }
                if self.casting && !was_casting {
                    self.stop_all(a);
                }
            }
            Input::Opening { file } => self.opening(file, a),
            Input::OpenRefused { loading } => self.open_refused(loading, a),
            Input::Loaded {
                file,
                media,
                loading,
            } => self.loaded(file, Some(media), loading, a),
            Input::Closed { file } => self.loaded(file, None, false, a),
            Input::Tracks(tracks) => {
                if let Some(media) = self.media.as_mut() {
                    media.tracks = tracks.to_vec();
                }
            }
            Input::ToggleGeneration => {
                if self.generation.is_some() {
                    self.stop_generation(true, a);
                } else {
                    self.start_generation(Select::Yes, a);
                }
            }
            Input::ToggleTranslation => self.toggle_translation(a),
            Input::StopAll => self.stop_all(a),
            Input::UserChoseSubtitle => self.user_chose_subtitle(a),
            Input::AutomaticOption(on) => self.automatic_option(on, a),
            Input::CheckProcessor => self.check_processor(a),
            Input::HardwareWanted => self.read_hardware(a),
            Input::DeleteModels => self.ask_to_delete(a),
            Input::Event(event) => {
                if self.event(event, a) == Told::Progress {
                    self.sync_working(a);
                    return actions;
                }
            }
            Input::Shutdown => {
                self.withdraw_question(false, a);
                self.auto.opt_in_ends();
                self.stop_all(a);
                self.shutting_down = true;
                return actions;
            }
        }
        // Whatever changed may be what one of these waited for.
        self.follow_audio(a);
        self.look_up_generated(a);
        self.check(a);
        self.sync_working(a);
        actions
    }

    /// Whether this report says more than another position. An application whose surroundings are not
    /// at hand need not ask for them otherwise.
    pub fn notices(&self, playback: &Playback) -> bool {
        !self.now.fresh
            || self.now.choosing
            || self.now.path.as_deref() != playback.path
            || self.now.audio != playback.audio
            || self.now.subtitle != playback.subtitle
    }

    /// Keeps the surroundings; false when they are the ones known.
    fn take_in(&mut self, around: &Surroundings) -> bool {
        let settings = around.settings;
        let same = self.interface == around.interface
            && self.casting == around.casting
            && self.panel_open == around.panel_open
            && self.models_in_use == around.models_in_use
            && self.settings == *settings;
        if same {
            return false;
        }
        // Another model, or a processor check made elsewhere: the engine is another one.
        let engine = self.settings.translation_choice != settings.translation_choice
            || self.settings.translation_cpu_check != settings.translation_cpu_check;
        let mode = self.settings.subtitle_mode != settings.subtitle_mode;
        self.settings = settings.clone();
        self.interface = around.interface.to_string();
        self.casting = around.casting;
        self.panel_open = around.panel_open;
        self.models_in_use = around.models_in_use;
        if engine {
            self.auto.engine.refresh();
        }
        if mode {
            self.auto.look_again();
        }
        true
    }

    /// Keeps a setting, unless it is so already (the application saved what the user switched).
    fn save(&mut self, change: Change, a: &mut Actions) {
        let before = self.settings.clone();
        change.clone().apply(&mut self.settings);
        if self.settings != before {
            a.push(Action::Save(change));
        }
    }

    // ----- the file

    fn opening(&mut self, file: u64, a: &mut Actions) {
        self.file = file;
        self.loading = true;
        self.withdraw_question(false, a);
        self.auto.interrupt();
        self.show_original(a);
        // The answers under way are for the load before and will not count.
        self.generated.interrupt();
        self.translated.interrupt();
        self.look_up |= self.looking_up.take().is_some();
        self.auto.look_again();
    }

    /// The request is over and the file that was playing goes on: so does whatever ran for it. A
    /// request that was refused before it was told interrupted nothing.
    fn open_refused(&mut self, loading: bool, a: &mut Actions) {
        if !self.loading || loading {
            return;
        }
        self.loading = false;
        self.find_source(a);
        if let Some(files) = self.generated.resume() {
            self.swap_generated(files, a);
        }
        if let Some(files) = self.translated.resume() {
            self.swap_translated(files, a);
        }
    }

    /// Another load, of another file or of the same one, or of none. A run belongs to the load it
    /// started on, and a file that was just loaded has none of the tracks that were added before.
    fn loaded(&mut self, file: u64, media: Option<Media>, loading: bool, a: &mut Actions) {
        self.file = file;
        self.loading = loading;
        self.withdraw_question(false, a);
        self.show_original(a);
        self.stop_generation(false, a);
        let follow = self.follow.take();
        self.end_translation(false, a);
        self.follow = follow.filter(|f| f.goes_on_with(media.as_ref().map(|m| m.path.as_str())));
        self.generated = Swap::default();
        self.translated = Swap::default();
        // The first audio track of a load is not a switch.
        // The playback known names this file already, and not because it was the one before too.
        let path = |m: &Option<Media>| m.as_ref().map(|m| m.path.clone());
        let (before, new) = (path(&self.media), path(&media));
        self.now.fresh = new.is_some() && new == self.now.path && new != before;
        self.audio_seen = None;
        self.stream = None;
        self.looking_up = None;
        self.look_up = !self.abilities.measuring
            && media
                .as_ref()
                .is_some_and(|m| m.local && m.speech && has_audio(&m.tracks));
        self.auto
            .file_loaded(media.as_ref().map(|m| m.path.as_str()));
        self.media = media;
    }

    /// What the player holds is the loaded file, and no other is on its way.
    fn playing_here(&self) -> bool {
        !self.loading
            && self.now.fresh
            && self
                .media
                .as_ref()
                .is_some_and(|m| self.now.path.as_deref() == Some(m.path.as_str()))
    }

    // ----- the models

    fn ask_to_delete(&mut self, a: &mut Actions) {
        if self.models_busy() {
            a.push(Action::Notice(Notice::ModelsBusy));
        } else if self.deleting == Deleting::No {
            self.deleting = Deleting::Asking;
            a.push(Action::ConfirmDelete);
        }
    }

    /// The models are being deleted, or the question before it is open: no feature may start a run.
    pub fn deleting(&self) -> bool {
        self.deleting != Deleting::No
    }

    fn models_busy(&self) -> bool {
        self.models_in_use
            || models_busy(
                self.generation.as_ref().map(|r| r.phase),
                self.translation.as_ref().map(|t| t.phase),
            )
    }

    /// The user answered. Only now do the runs stop, the ones that only wait (for the playback, for
    /// the text): one that began to work while the question was open keeps its models.
    fn delete_answered(&mut self, yes: bool, a: &mut Actions) {
        if self.deleting != Deleting::Asking {
            return;
        }
        if !yes || self.models_busy() {
            self.deleting = Deleting::No;
            if yes {
                a.push(Action::Notice(Notice::ModelsBusy));
            }
            return;
        }
        self.deleting = Deleting::Running;
        // First: it stops the runs itself, and waits for their servers to let go of the files.
        a.push(Action::Work(Work::DeleteModels));
        self.stop_all(a);
    }

    // ----- what the threads say

    fn event(&mut self, event: SpeechEvent, a: &mut Actions) -> Told {
        let current = self.generation.as_ref().map(|r| r.session);
        match event {
            SpeechEvent::Translate(event) => return self.translate_event(event, a),
            SpeechEvent::Ask { session, question } => {
                let current = match question.translation {
                    true => self.translation.as_ref().map(|t| t.session),
                    false => current,
                };
                // A question that is dropped is answered with "no".
                if current == Some(session) {
                    a.push(Action::Ask(question));
                }
            }
            SpeechEvent::DeleteAnswer(yes) => self.delete_answered(yes, a),
            SpeechEvent::ModelsDeleted(done) => {
                self.deleting = Deleting::No;
                self.auto.engine.refresh();
                a.push(Action::Notice(match done {
                    true => Notice::ModelsDeleted,
                    false => Notice::DeleteFailed,
                }));
                a.push(Action::RefreshSettings);
            }
            // A late answer for an earlier load (of another file, or of this one before a reload).
            SpeechEvent::Cached { file, .. } | SpeechEvent::TrackAdded { file, .. }
                if file != self.file => {}
            SpeechEvent::Cached {
                srt,
                language,
                audio_index,
                spoken,
                ..
            } => {
                // One that a newer lookup overtook says nothing.
                let Some((_, spoken)) = self
                    .looking_up
                    .take_if(|(asked, by)| *asked == audio_index && *by == spoken)
                else {
                    return Told::Change;
                };
                if self.playing_stream() != Some(audio_index)
                    || self.settings.speech_language != spoken
                {
                    // The audio or the spoken language changed while the lookup ran: look again.
                    self.look_up = true;
                } else if let Some(srt) = srt
                    && shows_cached(
                        self.generation.as_ref().map(|r| r.audio_index),
                        self.generated.entry().map(|e| e.stream),
                        audio_index,
                    )
                {
                    // Shown when nothing generates, or when the run that moved to this audio has not
                    // shown its text yet.
                    let select = match self.now.subtitle.is_none()
                        && self.settings.subtitle_mode != SubtitleMode::Off
                    {
                        true => Select::New,
                        false => Select::No,
                    };
                    let stream = audio_index;
                    self.show_generated(srt, Generated { language, stream }, select, a);
                }
            }
            // The subtitles are tracks of the player: nothing here reads their lines.
            SpeechEvent::Cues { .. } => return Told::Progress,
            SpeechEvent::TrackAdded { id, .. } => {
                if let Some(files) = self.generated.answered(id) {
                    self.swap_generated(files, a);
                }
            }
            SpeechEvent::Phase { session, .. }
            | SpeechEvent::Progress { session, .. }
            | SpeechEvent::Track { session, .. }
            | SpeechEvent::Measured { session, .. }
            | SpeechEvent::Finished { session, .. }
                if current != Some(session) => {}
            SpeechEvent::Phase { phase, .. } => self.generation_phase(phase, a),
            SpeechEvent::Progress { percent, .. } => {
                if let Some(run) = self.generation.as_mut() {
                    run.percent = percent;
                    if let Phase::Downloading(part) = run.phase {
                        a.push(Action::Notice(Notice::Downloading(part, percent)));
                    }
                }
                return Told::Progress;
            }
            SpeechEvent::Track { srt, language, .. } => {
                if let Some(run) = self.generation.as_mut() {
                    let stream = run.audio_index;
                    let select = std::mem::replace(&mut run.select, Select::New);
                    self.show_generated(srt, Generated { language, stream }, select, a);
                    self.text_grew(a);
                }
            }
            SpeechEvent::Measured { rtf, .. } => {
                log::info!("speech: the turbo model runs at {rtf:.1}x real time");
                self.save(Change::TurboSpeed(rounded_speed(rtf)), a);
            }
            SpeechEvent::Finished { outcome, .. } => {
                self.generation = None;
                match outcome {
                    Outcome::Complete => a.push(Action::Notice(Notice::GenerationDone)),
                    Outcome::Failed(fail) => {
                        a.push(Action::Notice(Notice::GenerationFailed(fail)));
                    }
                    Outcome::Cancelled | Outcome::Declined => {}
                }
            }
        }
        Told::Change
    }

    // ----- what the window shows

    /// The generation in progress: its phase and percent.
    pub fn generation(&self) -> Option<(Phase, u8)> {
        self.generation.as_ref().map(|r| (r.phase, r.percent))
    }

    /// The translation in progress: its phase and percent.
    pub fn translation(&self) -> Option<(TPhase, u8)> {
        self.translation.as_ref().map(|t| (t.phase, t.percent))
    }

    /// The processor is being measured.
    pub fn calibrating(&self) -> bool {
        self.translation.as_ref().is_some_and(|t| t.calibrating)
    }

    /// The language subtitles are translated into.
    pub fn target(&self) -> String {
        translation_target(&self.settings.subtitle_languages, &self.interface)
    }

    /// Whether the subtitle shown can be translated.
    pub fn translate_avail(&self) -> TranslateAvail {
        if self.casting || self.media.is_none() {
            return TranslateAvail::NoSubtitle;
        }
        let selected = self.selected_subtitle();
        let spoken = selected.and_then(|t| self.subtitle_language(t));
        translate_avail(selected, spoken, &self.target())
    }

    /// The track the shown translation was made from, when the player still lists it.
    pub fn translation_original(&self) -> Option<i64> {
        if !self.translated.is(self.now.subtitle) {
            return None;
        }
        match &self.translated.entry()?.original {
            Shown::Track(id) => Some(*id),
            Shown::Generated(key) => (self.generated_key().as_ref() == Some(key))
                .then(|| self.generated.id())
                .flatten(),
        }
    }

    /// A modal question about the open file, or about the models it may be using, waits for its answer:
    /// the offer to translate, the consent to a download, the deletion of the models. The next file
    /// does not start by itself over it (`media::file_end`).
    pub fn asks(&self) -> bool {
        self.asks_itself() || crate::speech::events::question_open()
    }

    fn asks_itself(&self) -> bool {
        self.offers() || self.deleting == Deleting::Asking
    }

    /// An automatic translation is on and what is being watched is not translated yet.
    pub fn working(&self) -> bool {
        self.working
    }

    /// The hardware, once it was read; provisional while the card cannot be listed.
    pub fn hardware(&self) -> Option<&Arc<Hardware>> {
        self.hardware.as_ref()
    }

    /// The processor check measured under a debug override: it counts for this session only.
    pub fn session_check(&self) -> Option<&CpuCheck> {
        self.session_check.as_ref()
    }

    /// The processor checks known.
    fn verdicts(&self) -> Verdicts {
        Verdicts {
            saved: self.settings.translation_cpu_check.clone(),
            session: self.session_check.clone(),
        }
    }

    // ----- the subtitle shown

    fn selected_subtitle(&self) -> Option<&Track> {
        let id = self.now.subtitle?;
        let tracks = &self.media.as_ref()?.tracks;
        tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
    }

    /// The language of a subtitle track: the one heard for the generated one, the target for the
    /// translated one, the tag of the file for the others.
    fn subtitle_language<'a>(&'a self, track: &'a Track) -> Option<&'a str> {
        if self.generated.is(Some(track.id)) {
            self.generated.entry()?.language.as_deref()
        } else if self.translated.is(Some(track.id)) {
            Some(self.translated.entry()?.target.as_str())
        } else {
            track.lang.as_deref()
        }
    }

    /// The cache entry of the generated track: its file name without the extension. The entry the
    /// player shows, not one still on its way in.
    fn generated_key(&self) -> Option<String> {
        let stem = self.generated.file()?.file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    }

    /// The subtitles shown, as a translation reads them.
    fn shown(&self) -> Option<Shown> {
        if self.generated.is(self.now.subtitle) {
            self.generated_key().map(Shown::Generated)
        } else {
            self.now.subtitle.map(Shown::Track)
        }
    }
}

/// What an event changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Only how far a run is.
    Progress,
    Change,
}

#[cfg(test)]
mod tests;
