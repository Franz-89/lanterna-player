//! Random orders of inputs and answers, each from a fixed seed. The application's side is played here:
//! it remembers what the controller asked for, and answers with those events, late and more than once.
//! Every run it starts must have been asked for, and every line must be of what is open.

use super::*;
use crate::speech::lang::transcript_target;
use crate::speech::source::translation_target;

const SEEDS: u64 = 1000;
const STEPS: usize = 300;

/// Xorshift: the same seed gives the same order.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn chance(&mut self) -> bool {
        self.below(2) == 0
    }

    fn pick<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len() as u64) as usize].clone())
    }
}

/// What kind of input the actions answer.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// The file being opened was refused, and no other is on its way.
    Refused,
    Start,
    Translate,
    /// New text of the recognition at work.
    Text,
    /// The recognition at work ends with the whole text done.
    Done,
    /// The lookup of a saved translation is answered, or lost.
    Looked,
    Show,
    Other,
}

#[derive(Default)]
struct World {
    file: u64,
    /// The number of the file whose lines may be shown.
    loaded: Option<u64>,
    /// What was last loaded, while something is.
    media: Option<Media>,
    /// The audio stream of the entry.
    stream: Option<u32>,
    settings: Settings,
    casting: bool,
    deleting: bool,
    shut: bool,
    /// A translation the user asked for may go on when its text grows.
    caught_up: bool,
    told: bool,
    /// The same for one dropped because the audio seemed to be in its target; a Stop ends this wait.
    dropped: bool,
    /// A language was chosen and may start once what is saved for it is known.
    asked: bool,
    /// The whole text of the entry was recognized here.
    complete: bool,
    /// A read of the saved text of the entry gave no line: it may count as not saved.
    unreadable: bool,
    /// The runs asked for and neither stopped nor over, with the phase last told.
    recognising: Option<(u64, Phase)>,
    translating: Option<(u64, TPhase)>,
    sessions: Vec<u64>,
    lookups: Vec<Lookup>,
    saved: Vec<(u64, String)>,
    /// The reads, with the entry each was asked for.
    reads: Vec<(u64, PathBuf, String)>,
}

/// Two names only, so that the reads of different entries ask for the same file; mostly one, so that
/// a text often grows where a translation caught up with it.
fn srt(random: &mut Random) -> PathBuf {
    format!("/s/{}.srt", random.below(8) / 7).into()
}

impl World {
    /// The load, the spoken language and the audio stream of what is open: its lines say them.
    fn entry(&self) -> Option<String> {
        let load = self.loaded?;
        let spoken = &self.settings.speech_language;
        Some(format!("load {load} {spoken:?} stream {:?}", self.stream))
    }

    /// Nothing the user asked for is waited for any more.
    fn forget(&mut self) {
        self.caught_up = false;
        self.dropped = false;
        self.asked = false;
    }

    fn target(&self, interface: &str) -> String {
        let chosen = self.settings.transcript_language.as_deref();
        if let Some(chosen) = chosen.and_then(transcript_target) {
            return chosen.to_string();
        }
        translation_target(&self.settings.subtitle_languages, interface)
    }

    fn new_entry(&mut self) {
        self.complete = false;
        self.unreadable = false;
    }

    fn load(&mut self, media: Media) -> Input<'static> {
        self.file += 1;
        if self.media.as_ref().is_none_or(|m| m.path != media.path) {
            self.forget();
        }
        self.loaded = Some(self.file);
        self.stream = media.audio_index;
        self.media = Some(media.clone());
        self.new_entry();
        Input::Loaded {
            file: self.file,
            media,
        }
    }

    fn audio_stream(&mut self, stream: Option<u32>) {
        if stream.is_some() && self.media.is_some() && stream != self.stream {
            self.stream = stream;
            self.forget();
            self.new_entry();
        }
    }

    /// Takes what was asked for, checking that it can be.
    fn carry_out(&mut self, actions: &[Action], kind: Kind, seed: u64) {
        for action in actions {
            let open = self.loaded.is_some();
            match action {
                Action::Recognise(request) => {
                    assert!(open && !self.casting && !self.shut, "seed {seed}");
                    assert_eq!(kind, Kind::Start, "seed {seed}: unasked recognition");
                    assert!(
                        !self.deleting && (!self.complete || self.unreadable),
                        "seed {seed}"
                    );
                    assert_eq!(Some(request.audio_index), self.stream, "seed {seed}");
                    assert_eq!(request.language, self.settings.speech_language);
                    assert_eq!(self.recognising, None, "seed {seed}: two recognitions");
                    self.recognising = Some((request.session, Phase::Preparing));
                    // A whole text that could not be read is being done again.
                    self.complete = false;
                    self.sessions.push(request.session);
                }
                Action::Translate(request) => {
                    assert!(open && !self.casting && !self.shut, "seed {seed}");
                    let waited = self.caught_up || self.dropped || self.asked;
                    let followed = matches!(kind, Kind::Text | Kind::Done) && waited;
                    // A choice starts when its saved copy is answered, or once a file that was
                    // being opened is refused.
                    let answered = matches!(kind, Kind::Looked | Kind::Refused) && self.asked;
                    self.forget();
                    // Before the first news of its surroundings it has no interface language.
                    let interface = if self.told { "en" } else { "" };
                    let target = self.target(interface);
                    assert_eq!(request.target, target, "seed {seed}");
                    assert!(
                        kind == Kind::Translate || followed || answered,
                        "seed {seed}: unasked translation"
                    );
                    assert!(!self.deleting, "seed {seed}");
                    assert_eq!(self.translating, None, "seed {seed}: two translations");
                    self.translating = Some((request.session, TPhase::Preparing));
                    self.sessions.push(request.session);
                }
                Action::StopRecognition => {
                    assert!(self.recognising.take().is_some(), "seed {seed}");
                }
                Action::StopTranslation => {
                    assert!(self.translating.take().is_some(), "seed {seed}");
                    // New text stops a translation only when its language makes it needless.
                    self.dropped |= kind == Kind::Text;
                }
                Action::LookUp(lookup) => {
                    assert!(open && !self.shut, "seed {seed}");
                    assert_eq!(lookup.file, self.file, "seed {seed}");
                    self.lookups.push(lookup.clone());
                }
                Action::LookUpTranslation(lookup) => {
                    assert!(open && !self.shut, "seed {seed}");
                    self.saved.push((lookup.request, lookup.target.clone()));
                }
                Action::ReadCues { request, srt } => {
                    assert!(open && !self.shut, "seed {seed}");
                    let entry = self.entry().unwrap_or_default();
                    self.reads.push((*request, srt.clone(), entry));
                }
                Action::ModelsBusy => {
                    assert!(self.deleting, "seed {seed}");
                    let chosen = matches!(kind, Kind::Looked | Kind::Refused) && self.asked;
                    assert!(
                        matches!(kind, Kind::Start | Kind::Translate) || chosen,
                        "seed {seed}"
                    );
                }
                // The app writes it down; another target drops what was asked for.
                Action::KeepTranscriptLanguage(code) => {
                    assert_eq!(kind, Kind::Translate, "seed {seed}");
                    let interface = if self.told { "en" } else { "" };
                    let before = self.target(interface);
                    self.settings.transcript_language = Some(code.clone());
                    if self.target(interface) != before {
                        self.caught_up = false;
                        self.dropped = false;
                    }
                }
                Action::Ask(_)
                | Action::KeepTurboSpeed(_)
                | Action::KeepCpuCheck(_)
                | Action::Announce(_)
                | Action::Changed => {}
            }
        }
    }

    /// An event of a run, or an answer to something asked, maybe long ago.
    fn event(&mut self, random: &mut Random) -> Option<(SpeechEvent, Kind)> {
        // Mostly of a run at work, sometimes of one that is gone.
        let running = [self.recognising.map(|r| r.0), self.translating.map(|t| t.0)];
        let session = match random.below(4) {
            0 => random.pick(&self.sessions)?,
            _ => random.pick(&running.into_iter().flatten().collect::<Vec<_>>())?,
        };
        let translation = |event| Some((SpeechEvent::Translate(event), Kind::Other));
        let of_recognition = self.recognising.is_some_and(|r| r.0 == session);
        let of_translation = self.translating.is_some_and(|t| t.0 == session);
        let event = match random.below(11) {
            0 => {
                let phase = random.pick(&[
                    Phase::Preparing,
                    Phase::Generating,
                    Phase::Waiting,
                    Phase::Downloading(crate::speech::install::Part::Model),
                ])?;
                if let Some(run) = self.recognising.as_mut().filter(|_| of_recognition) {
                    run.1 = phase;
                }
                SpeechEvent::Phase { session, phase }
            }
            1 => SpeechEvent::Progress {
                session,
                percent: random.below(101) as u8,
            },
            2 => {
                let kind = match of_recognition {
                    true => Kind::Text,
                    false => Kind::Other,
                };
                let track = SpeechEvent::Track {
                    session,
                    srt: srt(random),
                    language: random.pick(&[None, Some("en".into()), Some("it".into())])?,
                };
                return Some((track, kind));
            }
            3 => {
                let outcome = random.pick(&[
                    Outcome::Complete,
                    Outcome::Cancelled,
                    Outcome::Declined,
                    Outcome::Failed(Fail::Engine),
                ])?;
                let mut kind = Kind::Other;
                if of_recognition {
                    self.recognising = None;
                    self.complete |= outcome == Outcome::Complete;
                    if outcome == Outcome::Complete {
                        kind = Kind::Done;
                    }
                }
                return Some((SpeechEvent::Finished { session, outcome }, kind));
            }
            4 => SpeechEvent::Ask {
                session,
                question: question(random.chance()),
            },
            5 => SpeechEvent::Measured {
                session,
                rtf: random.below(50) as f64 / 10.0,
            },
            6 => {
                let phase = random.pick(&[
                    TPhase::Preparing,
                    TPhase::Downloading,
                    TPhase::Translating,
                    TPhase::Waiting,
                ])?;
                if let Some(run) = self.translating.as_mut().filter(|_| of_translation) {
                    run.1 = phase;
                }
                return translation(TranslateEvent::Phase { session, phase });
            }
            7 => {
                let srt = format!("/s/tr-{}.srt", random.below(2)).into();
                return translation(TranslateEvent::Track { session, srt });
            }
            8 => {
                let check = random.chance().then(|| CpuCheck {
                    cpu: "cpu".into(),
                    model: "light".into(),
                    secs: 4.0,
                    limit: 10.0,
                });
                let persist = random.chance();
                return translation(TranslateEvent::Calibrated {
                    session,
                    check,
                    persist,
                });
            }
            _ => {
                let outcome = random.pick(&[
                    TOutcome::Complete,
                    TOutcome::UpTo,
                    TOutcome::UpTo,
                    TOutcome::UpTo,
                    TOutcome::UpTo,
                    TOutcome::Cancelled,
                    TOutcome::Declined,
                    TOutcome::NotReady,
                    TOutcome::TooSlow,
                    TOutcome::Failed(TFail::Engine),
                ])?;
                if of_translation {
                    self.translating = None;
                    self.caught_up |= outcome == TOutcome::UpTo;
                }
                return translation(TranslateEvent::Finished { session, outcome });
            }
        };
        Some((event, Kind::Other))
    }

    fn answer(&mut self, random: &mut Random) -> Option<SpeechEvent> {
        match random.below(3) {
            0 => {
                let lookup = random.pick(&self.lookups)?;
                let percent = random.below(101) as u8;
                Some(SpeechEvent::Cached {
                    srt: random.chance().then(|| srt(random)),
                    language: random.pick(&[None, Some("en".into())])?,
                    file: lookup.file,
                    audio_index: lookup.audio_index,
                    spoken: lookup.spoken,
                    percent,
                    complete: percent == 100,
                })
            }
            1 => {
                let (request, target) = random.pick(&self.saved)?;
                if random.below(8) == 0 {
                    let lost = TranslateEvent::LookupAbandoned { request };
                    return Some(SpeechEvent::Translate(lost));
                }
                let srt = format!("/s/tr-{}.srt", random.below(2));
                Some(SpeechEvent::Translate(TranslateEvent::Cached {
                    request,
                    target,
                    srt: random.chance().then(|| srt.into()),
                    complete: random.chance(),
                }))
            }
            _ => {
                let (request, srt, entry) = random.pick(&self.reads)?;
                let line = match srt.to_string_lossy().contains("/tr-") {
                    true => format!("tr {entry}"),
                    false => entry,
                };
                let lines = random.below(3) as usize;
                let text = !srt.to_string_lossy().contains("/tr-");
                self.unreadable |= lines == 0 && text && self.entry().is_some_and(|e| line == e);
                Some(SpeechEvent::Cues {
                    request,
                    srt,
                    cues: cues(&[line.as_str(), line.as_str()][..lines]),
                })
            }
        }
    }
}

#[test]
fn any_order_of_inputs_keeps_the_rules() {
    for seed in 1..=SEEDS {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut c = Controller::new(random.below(8) != 0);
        let mut world = World::default();
        for step in 0..STEPS {
            let event;
            let settings;
            let mut kind = Kind::Other;
            // Every other seed is calm: what ends a run is rare, so that a run gets far.
            let calm = seed % 2 == 0;
            let mut choice = random.below(28);
            if calm && step == 0 {
                choice = 0;
            } else if calm && matches!(choice, 0..=5 | 9 | 12 | 14..=16) && random.below(8) != 0 {
                choice = 17 + random.below(11);
            }
            let input = match choice {
                0 => {
                    let path = format!("/music/{}.mp3", world.file + 1);
                    let media = Media {
                        duration: if random.below(8) == 0 { 0.0 } else { 100.0 },
                        local: random.below(8) != 0,
                        transcript: random.below(8) != 0,
                        audio_index: random.pick(&[None, Some(0), Some(0), Some(1)]).flatten(),
                        ..media(&path)
                    };
                    world.load(media)
                }
                1 if random.chance() => {
                    world.file += 1;
                    world.loaded = None;
                    world.media = None;
                    world.forget();
                    world.new_entry();
                    Input::Closed { file: world.file }
                }
                2 if random.chance() => {
                    world.file += 1;
                    Input::Opening { file: world.file }
                }
                3 => {
                    let loading = random.below(4) == 0;
                    if !loading {
                        kind = Kind::Refused;
                    }
                    Input::OpenRefused { loading }
                }
                4 => {
                    let spoken = random
                        .pick(&[None, None, None, Some("en".into())])
                        .flatten();
                    if spoken != world.settings.speech_language {
                        world.forget();
                        world.new_entry();
                    }
                    world.settings.speech_language = spoken;
                    let target = vec![
                        random
                            .pick(&["it".to_string(), "it".into(), "en".into()])
                            .unwrap(),
                    ];
                    let before = world.target("en");
                    world.settings.subtitle_languages = target;
                    // A chosen language is above the preference.
                    if world.target("en") != before {
                        world.forget();
                    }
                    world.casting = random.below(6) == 0;
                    if world.casting {
                        world.forget();
                    }
                    world.told = true;
                    world.deleting = random.below(6) == 0;
                    settings = world.settings.clone();
                    Input::Surroundings {
                        settings: &settings,
                        interface: "en",
                        casting: world.casting,
                        models_deleting: world.deleting,
                    }
                }
                5 => {
                    let stream = random.pick(&[None, Some(0), Some(0), Some(1)]).flatten();
                    world.audio_stream(stream);
                    Input::AudioStream(stream)
                }
                6 => Input::Playback {
                    position: random.below(30) as f64,
                },
                7 | 8 => {
                    kind = Kind::Start;
                    Input::Start
                }
                9 => {
                    world.dropped = false;
                    Input::Stop
                }
                10 | 11 => {
                    kind = Kind::Translate;
                    world.asked = true;
                    let code = random.pick(&["it", "it", "en", "fr", "nl"]).unwrap();
                    Input::Translate(code.into())
                }
                12 if random.chance() => {
                    world.forget();
                    Input::StopTranslation
                }
                13 => {
                    kind = Kind::Show;
                    Input::ShowTranslations(random.chance())
                }
                14 if random.below(40) == 0 => {
                    world.shut = true;
                    Input::Shutdown
                }
                // The same load says more, or less, about itself.
                15 => {
                    let current = world.loaded == Some(world.file);
                    let Some(mut media) = world.media.clone().filter(|_| current) else {
                        continue;
                    };
                    media.duration = random.pick(&[0.0, 100.0]).unwrap();
                    let stream = random.pick(&[None, Some(0), Some(0), Some(1)]).flatten();
                    world.audio_stream(stream);
                    let known = world.media.as_mut().unwrap();
                    if media.duration > 0.0 {
                        known.duration = media.duration;
                    }
                    media.audio_index = stream;
                    Input::Loaded {
                        file: world.file,
                        media,
                    }
                }
                // The same file is loaded again.
                16 => {
                    let Some(media) = world.media.clone() else {
                        continue;
                    };
                    world.load(media)
                }
                n => {
                    let next = match n < 24 {
                        true => world.event(&mut random),
                        false => world.answer(&mut random).map(|event| {
                            let kind = match event {
                                SpeechEvent::Translate(_) => Kind::Looked,
                                _ => Kind::Other,
                            };
                            (event, kind)
                        }),
                    };
                    let Some(next) = next else { continue };
                    (event, kind) = next;
                    Input::Event(event)
                }
            };
            let shown = c.shows_translations();
            let actions = c.on(input);
            world.carry_out(&actions, kind, seed);
            let at = format!("seed {seed} step {step}");
            match kind {
                Kind::Show => {}
                Kind::Translate => assert!(c.shows_translations() || !shown, "{at}"),
                _ => assert_eq!(c.shows_translations(), shown, "{at}"),
            }
            assert_eq!(
                c.busy(),
                world.translating.is_some()
                    || crate::speech::run::models_busy(world.recognising.map(|r| r.1), None),
                "{at}"
            );
            assert_eq!(
                matches!(c.status(), Status::Working { .. }),
                world.recognising.is_some(),
                "{at}"
            );
            // At work: a run, or a followed translation waiting for the recognition at work.
            let working = matches!(c.translation(), Translation::Working { .. });
            if world.translating.is_some() {
                assert!(working, "{at}");
            } else if working {
                assert!(
                    world.asked
                        || world.recognising.is_some() && (world.caught_up || world.dropped),
                    "{at}: at work with nothing"
                );
            }
            if world.complete {
                assert!(
                    matches!(
                        c.status(),
                        Status::Ready | Status::NoSpeech | Status::Reading | Status::Unavailable(_)
                    ) || (world.unreadable && c.status() == Status::Empty),
                    "{at}: a whole text undone, {:?}",
                    c.status()
                );
            }
            let own = world.entry();
            let translated = own.as_ref().map(|entry| format!("tr {entry}"));
            for line in c.lines() {
                assert_eq!(
                    Some(&line.text),
                    own.as_ref(),
                    "{at}: lines of another entry"
                );
                if let Some(translation) = &line.translation {
                    assert_eq!(
                        Some(translation),
                        translated.as_ref(),
                        "{at}: of another entry"
                    );
                }
            }
            assert!(c.current().is_none_or(|i| i < c.lines().len()), "{at}");
            // From here on the controller takes nothing in.
            if world.shut {
                break;
            }
        }
    }
}
