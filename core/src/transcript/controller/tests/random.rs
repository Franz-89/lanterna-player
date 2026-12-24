//! Random orders of inputs and answers, each from a fixed seed. The application's side is played here:
//! it remembers what the controller asked for, and answers with those events, late and more than once.

use super::*;

const SEEDS: u64 = 400;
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

#[derive(Default)]
struct World {
    file: u64,
    /// The number of the file whose lines may be shown.
    loaded: Option<u64>,
    settings: Settings,
    casting: bool,
    shut: bool,
    /// The runs asked for and neither stopped nor over, with the phase last told.
    recognising: Option<(u64, Phase)>,
    translating: Option<(u64, TPhase)>,
    sessions: Vec<u64>,
    lookups: Vec<Lookup>,
    saved: Vec<(u64, String)>,
    /// The reads, with the file each was asked for.
    reads: Vec<(u64, PathBuf, u64)>,
}

impl World {
    fn srt(&self, random: &mut Random) -> PathBuf {
        let file = self.loaded.unwrap_or(0);
        format!("/s/{file}-{}.srt", random.below(2)).into()
    }

    /// Takes what was asked for, checking that it can be.
    fn carry_out(&mut self, actions: &[Action], seed: u64) {
        for action in actions {
            let open = self.loaded.is_some();
            match action {
                Action::Recognise(request) => {
                    assert!(open && !self.casting && !self.shut, "seed {seed}");
                    assert_eq!(self.recognising, None, "seed {seed}: two recognitions");
                    self.recognising = Some((request.session, Phase::Preparing));
                    self.sessions.push(request.session);
                }
                Action::Translate(request) => {
                    assert!(open && !self.casting && !self.shut, "seed {seed}");
                    assert_eq!(self.translating, None, "seed {seed}: two translations");
                    self.translating = Some((request.session, TPhase::Preparing));
                    self.sessions.push(request.session);
                }
                Action::StopRecognition => {
                    assert!(self.recognising.take().is_some(), "seed {seed}");
                }
                Action::StopTranslation => {
                    assert!(self.translating.take().is_some(), "seed {seed}");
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
                    let file = self.loaded.unwrap_or(0);
                    self.reads.push((*request, srt.clone(), file));
                }
                Action::Ask(_)
                | Action::KeepTurboSpeed(_)
                | Action::KeepCpuCheck(_)
                | Action::Changed => {}
            }
        }
    }

    /// An event of a run, or an answer to something asked, maybe long ago.
    fn event(&mut self, random: &mut Random) -> Option<SpeechEvent> {
        // Mostly of a run at work, sometimes of one that is gone.
        let running = [self.recognising.map(|r| r.0), self.translating.map(|t| t.0)];
        let session = match random.below(4) {
            0 => random.pick(&self.sessions)?,
            _ => random.pick(&running.into_iter().flatten().collect::<Vec<_>>())?,
        };
        let translation = |event| Some(SpeechEvent::Translate(event));
        Some(match random.below(9) {
            0 => {
                let phase = random.pick(&[
                    Phase::Preparing,
                    Phase::Generating,
                    Phase::Waiting,
                    Phase::Downloading(crate::speech::install::Part::Model),
                ])?;
                if let Some(run) = self.recognising.as_mut().filter(|r| r.0 == session) {
                    run.1 = phase;
                }
                SpeechEvent::Phase { session, phase }
            }
            1 => SpeechEvent::Progress {
                session,
                percent: random.below(101) as u8,
            },
            2 => SpeechEvent::Track {
                session,
                srt: self.srt(random),
                language: random.pick(&[None, Some("en".into()), Some("it".into())])?,
            },
            3 => {
                if self.recognising.is_some_and(|r| r.0 == session) {
                    self.recognising = None;
                }
                let outcome = random.pick(&[
                    Outcome::Complete,
                    Outcome::Cancelled,
                    Outcome::Declined,
                    Outcome::Failed(Fail::Engine),
                ])?;
                SpeechEvent::Finished { session, outcome }
            }
            4 => SpeechEvent::Ask {
                session,
                question: question(random.chance()),
            },
            5 => {
                let phase = random.pick(&[
                    TPhase::Preparing,
                    TPhase::Downloading,
                    TPhase::Translating,
                    TPhase::Waiting,
                ])?;
                if let Some(run) = self.translating.as_mut().filter(|t| t.0 == session) {
                    run.1 = phase;
                }
                return translation(TranslateEvent::Phase { session, phase });
            }
            6 => {
                let srt = format!("/s/tr-{}.srt", self.loaded.unwrap_or(0)).into();
                return translation(TranslateEvent::Track { session, srt });
            }
            _ => {
                if self.translating.is_some_and(|t| t.0 == session) {
                    self.translating = None;
                }
                let outcome = random.pick(&[
                    TOutcome::Complete,
                    TOutcome::UpTo,
                    TOutcome::Cancelled,
                    TOutcome::Declined,
                    TOutcome::Failed(TFail::Engine),
                ])?;
                return translation(TranslateEvent::Finished { session, outcome });
            }
        })
    }

    fn answer(&mut self, random: &mut Random) -> Option<SpeechEvent> {
        match random.below(3) {
            0 => {
                let lookup = random.pick(&self.lookups)?;
                let percent = random.below(101) as u8;
                Some(SpeechEvent::Cached {
                    srt: random.chance().then(|| self.srt(random)),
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
                let srt = format!("/s/tr-{}.srt", self.loaded.unwrap_or(0));
                Some(SpeechEvent::Translate(TranslateEvent::Cached {
                    request,
                    target,
                    srt: random.chance().then(|| srt.into()),
                    complete: random.chance(),
                }))
            }
            _ => {
                let (request, srt, file) = random.pick(&self.reads)?;
                let line = match srt.to_string_lossy().contains("/tr-") {
                    true => format!("tr file {file}"),
                    false => format!("file {file}"),
                };
                Some(SpeechEvent::Cues {
                    request,
                    srt,
                    cues: cues(&[line.as_str(), line.as_str()][..random.below(3) as usize]),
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
            let input = match random.below(24) {
                0 => {
                    world.file += 1;
                    let media = Media {
                        duration: if random.below(8) == 0 { 0.0 } else { 100.0 },
                        local: random.below(8) != 0,
                        transcript: random.below(8) != 0,
                        audio_index: random.pick(&[None, Some(0), Some(0), Some(1)]).flatten(),
                        ..media(&format!("/music/{}.mp3", world.file))
                    };
                    world.loaded = Some(world.file);
                    Input::Loaded {
                        file: world.file,
                        media,
                    }
                }
                1 if random.chance() => {
                    world.file += 1;
                    world.loaded = None;
                    Input::Closed { file: world.file }
                }
                2 if random.chance() => {
                    world.file += 1;
                    Input::Opening { file: world.file }
                }
                3 => Input::OpenRefused,
                4 => {
                    world.settings.speech_language =
                        random.pick(&[None, None, Some("en".into())]).flatten();
                    world.settings.subtitle_languages =
                        vec![random.pick(&["it".to_string(), "en".to_string()]).unwrap()];
                    world.casting = random.below(4) == 0;
                    settings = world.settings.clone();
                    Input::Surroundings {
                        settings: &settings,
                        interface: "en",
                        casting: world.casting,
                    }
                }
                5 => Input::AudioStream(random.pick(&[None, Some(0), Some(1)]).flatten()),
                6 => Input::Playback {
                    position: random.below(30) as f64,
                },
                7 | 8 => Input::Start,
                9 => Input::Stop,
                10 | 11 => Input::Translate,
                12 => Input::StopTranslation,
                13 => Input::ShowTranslations(random.chance()),
                14 if random.below(40) == 0 => {
                    world.shut = true;
                    Input::Shutdown
                }
                n => {
                    let next = match n < 20 {
                        true => world.event(&mut random),
                        false => world.answer(&mut random),
                    };
                    let Some(next) = next else { continue };
                    event = next;
                    Input::Event(event)
                }
            };
            let actions = c.on(input);
            world.carry_out(&actions, seed);
            let at = format!("seed {seed} step {step}");
            assert_eq!(
                c.busy(),
                crate::speech::run::models_busy(
                    world.recognising.map(|r| r.1),
                    world.translating.map(|t| t.1)
                ),
                "{at}"
            );
            assert_eq!(
                matches!(c.status(), Status::Working { .. }),
                world.recognising.is_some(),
                "{at}"
            );
            assert_eq!(
                matches!(c.translation(), Translation::Working { .. }),
                world.translating.is_some(),
                "{at}"
            );
            let own = world.loaded.map(|file| format!("file {file}"));
            let translated = world.loaded.map(|file| format!("tr file {file}"));
            for line in c.lines() {
                assert_eq!(
                    Some(&line.text),
                    own.as_ref(),
                    "{at}: lines of another file"
                );
                if let Some(translation) = &line.translation {
                    assert_eq!(
                        Some(translation),
                        translated.as_ref(),
                        "{at}: of another file"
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
