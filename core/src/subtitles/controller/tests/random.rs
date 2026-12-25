//! Random orders of everything that can happen, against a small world: a player with a queue of commands,
//! two kinds of workers, and events that arrive late. What must always hold is checked at every step
//! and once more after the world has come to rest. A failure names its seed: `LANTERNA_SPEECH_SEED=n`
//! plays that one alone and prints it, `LANTERNA_SPEECH_SEEDS=n` plays the seeds up to `n`.

use std::collections::{HashMap, HashSet, VecDeque};

use super::*;

const SEEDS: u64 = 2000;
const STEPS: usize = 120;

/// The generator `splitmix64`.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// The two tracks of the feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Generated,
    Translated,
}

/// What mpv holds.
#[derive(Debug, Clone, Default)]
struct Film {
    path: Option<&'static str>,
    audio: Option<i64>,
    subtitle: Option<i64>,
    /// The tracks the feature added: the file and the number.
    added: Vec<(PathBuf, i64)>,
}

/// A thread at work.
#[derive(Debug)]
struct Worker {
    session: u64,
    /// The file load it was started in.
    load: u64,
    stopped: bool,
    /// It has got to the text.
    working: bool,
    kind: Kind,
    srt: PathBuf,
    /// It only gets the engine ready.
    setup: bool,
    follows: bool,
}

struct World {
    b: Bench,
    random: Random,
    /// What the viewer does in this world: with everything at once the rarer orders drown.
    habits: Vec<usize>,
    /// How often the player fails, in percent, and how often a file is asked for or loaded.
    failures: usize,
    restless: usize,
    film: Film,
    next_id: i64,
    workers: Vec<Worker>,
    /// What the threads and the dialogs say, in order.
    events: VecDeque<SpeechEvent>,
    /// What the player says: how it was when it spoke.
    reports: VecDeque<(Film, bool)>,
    jobs: VecDeque<PlayerWork>,
    /// Counts what was loaded.
    load: u64,
    /// Files asked for whose fate is open.
    asked_for: Vec<&'static str>,
    /// Sessions whose end the controller knows: it stopped them or heard `Finished`.
    over: HashSet<u64>,
    launched: HashSet<u64>,
    /// Runs the viewer asked for that have no text yet.
    by_hand: HashSet<u64>,
    /// The swap the controller waits for: the file load it was asked in, and the run
    /// asked for by the viewer whose text it selects.
    in_flight: HashMap<Kind, (u64, Option<u64>)>,
    /// A track with text of a run that the viewer has not seen yet.
    owed: HashSet<Kind>,
    /// The player has had the track since the file was loaded: only one asked for is selected.
    known: HashSet<Kind>,
    /// The run with text the viewer asked for, until a swap that selects it was heard of.
    asked: HashMap<Kind, u64>,
    hidden: bool,
    resting: bool,
    log: Vec<String>,
}

const FILMS: [&str; 2] = ["/films/a.mkv", "/films/b.mkv"];

impl World {
    fn new(seed: u64) -> World {
        let mut random = Random(seed);
        let mut b = Bench::new();
        b.settings.translate_auto = random.chance(50);
        b.settings.translate_never_ask = random.chance(50);
        let habits = (0..16).filter(|_| random.chance(40)).collect();
        World {
            b,
            habits,
            failures: random.pick(&[0, 10, 40]),
            restless: random.pick(&[0, 30, 100]),
            random,
            film: Film::default(),
            next_id: 10,
            workers: Vec::new(),
            events: VecDeque::new(),
            reports: VecDeque::new(),
            jobs: VecDeque::new(),
            load: 0,
            asked_for: Vec::new(),
            over: HashSet::new(),
            launched: HashSet::new(),
            by_hand: HashSet::new(),
            in_flight: HashMap::new(),
            owed: HashSet::new(),
            known: HashSet::new(),
            asked: HashMap::new(),
            hidden: false,
            resting: false,
            log: Vec::new(),
        }
    }

    // ----- the controller

    fn tell(&mut self, input: Input) {
        self.log.push(match &input {
            Input::Tracks(tracks) => format!("Tracks {:?}", tracks.len()),
            input => format!("{input:?}"),
        });
        for action in self.b.on(input) {
            self.log.push(format!("    -> {}", word(&action)));
            self.act(action);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Work(work) => self.work(work),
            Action::Player(work) => self.ask_player(work),
            Action::Ask(question) => question.answer(self.random.chance(80)),
            Action::AskAutomatic { id, .. } | Action::WithdrawQuestion { id } => {
                // Answered some time later; one that was withdrawn is answered with "no".
                let yes = matches!(action, Action::AskAutomatic { .. })
                    && !self.resting
                    && self.random.chance(50);
                let never = !yes && self.random.chance(10);
                self.say(TranslateEvent::Answered { id, yes, never });
            }
            Action::ConfirmDelete => {
                let yes = self.random.chance(50);
                self.events.push_back(SpeechEvent::DeleteAnswer(yes));
            }
            Action::Notice(_) | Action::Save(_) | Action::RefreshSettings | Action::Working(_) => {}
        }
    }

    fn say(&mut self, event: TranslateEvent) {
        self.events.push_back(SpeechEvent::Translate(event));
    }

    fn work(&mut self, work: Work) {
        match work {
            Work::Generate { request: r, .. } => {
                self.begins(r.session, Kind::Generated);
                let film = r.media.file_stem().unwrap().to_string_lossy().into_owned();
                self.workers.push(Worker {
                    session: r.session,
                    load: self.load,
                    stopped: false,
                    working: false,
                    kind: Kind::Generated,
                    srt: format!("/s/g-{film}-{}.srt", r.audio_index).into(),
                    setup: false,
                    follows: false,
                });
            }
            Work::Translate { request: r, .. } => {
                self.begins(r.session, Kind::Translated);
                let follows = matches!(r.source, Source::Generated { .. });
                self.workers.push(Worker {
                    session: r.session,
                    load: self.load,
                    stopped: false,
                    working: false,
                    kind: Kind::Translated,
                    srt: format!("/s/t-{}-{}.srt", r.source_tag, r.target).into(),
                    setup: r.setup_only,
                    follows,
                });
            }
            Work::StopGeneration => self.stop(Kind::Generated),
            Work::StopTranslation => self.stop(Kind::Translated),
            Work::DeleteModels => {
                self.stop(Kind::Generated);
                self.stop(Kind::Translated);
                self.events.push_back(SpeechEvent::ModelsDeleted(true));
            }
            Work::LookUp(l) => {
                let film = &l.path[7..8];
                let srt = self.random.chance(40);
                let srt = srt.then(|| format!("/s/g-{film}-{}.srt", l.audio_index).into());
                self.events.push_back(SpeechEvent::Cached {
                    srt,
                    language: Some("en".into()),
                    file: l.file,
                    audio_index: l.audio_index,
                    spoken: l.spoken,
                    percent: 0,
                    complete: false,
                });
            }
            Work::LookUpTranslation(l) => self.looked_up(l),
            Work::ReadHardware => {}
            Work::ProbeEngine { request, .. } => {
                let ready = self.resting || self.random.chance(70);
                let local = Local {
                    unavailable: !ready && self.random.chance(30),
                    ready,
                    calibrates: self.random.chance(20),
                    definitive: self.random.chance(90),
                    passing: self.random.chance(50),
                };
                self.say(TranslateEvent::Local { request, local });
            }
        }
    }

    fn looked_up(&mut self, l: TranslationLookup) {
        let srt = self.random.chance(20);
        let srt = srt.then(|| format!("/s/t-{}-{}.srt", l.source_tag, l.target).into());
        let complete = self.random.chance(50);
        self.say(TranslateEvent::Cached {
            request: l.request,
            target: l.target,
            srt,
            complete,
        });
    }

    fn begins(&mut self, session: u64, kind: Kind) {
        assert!(self.launched.insert(session), "{session} is started once");
        assert!(!self.over.contains(&session), "{session} was dropped");
        for worker in self.workers.iter().filter(|w| w.kind == kind) {
            let ended = worker.stopped || self.over.contains(&worker.session);
            assert!(ended, "{} is still at work", worker.session);
        }
    }

    fn stop(&mut self, kind: Kind) {
        for worker in self.workers.iter_mut().filter(|w| w.kind == kind) {
            worker.stopped = true;
            self.over.insert(worker.session);
        }
    }

    fn current(&self, kind: Kind) -> Option<u64> {
        match kind {
            Kind::Generated => self.b.c.generation.as_ref().map(|r| r.session),
            Kind::Translated => self.b.c.translation.as_ref().map(|r| r.session),
        }
    }

    // ----- the player

    fn ask_player(&mut self, work: PlayerWork) {
        match &work {
            PlayerWork::Swap {
                title,
                file,
                select,
                ..
            } => {
                assert_eq!(*file, self.b.file);
                let kind = kind_of(title);
                let load = (*file, self.asked.get(&kind).copied().filter(|_| *select));
                let before = self.in_flight.insert(kind, load);
                assert!(before.is_none(), "a swap over a swap in flight");
                let allowed = !self.known.contains(&kind) || self.asked.contains_key(&kind);
                assert!(
                    allowed || !*select,
                    "selected against the choice of the viewer"
                );
            }
            PlayerWork::FindSource { session, .. } => {
                assert!(!self.over.contains(session), "{session} was dropped");
                assert!(!self.launched.contains(session), "the source is known");
            }
            PlayerWork::FindSaved { .. } | PlayerWork::ShowSubtitles(_) => {}
        }
        self.jobs.push_back(work);
    }

    /// The player gets to the next command.
    fn player_works(&mut self) {
        let Some(job) = self.jobs.pop_front() else {
            return;
        };
        let current = |file: u64| file == self.b.file;
        match job {
            PlayerWork::Swap {
                file,
                title,
                remove,
                add,
                select,
                unless,
            } if current(file) => {
                let kind = kind_of(&title);
                let failed = !self.resting && self.random.chance(self.failures);
                let mut selected = select && !unless.is_some_and(|chose| chose.get());
                self.film.added.retain(|(srt, id)| {
                    let gone = remove.contains(srt) || *srt == add;
                    selected |= gone && self.film.subtitle == Some(*id);
                    !gone
                });
                let id = (!failed).then(|| {
                    self.next_id += 1;
                    self.film.added.push((add, self.next_id));
                    self.next_id
                });
                let known = |s: i64| s < 10 || self.film.added.iter().any(|(_, id)| *id == s);
                self.film.subtitle = match selected {
                    true => id,
                    false => self.film.subtitle.filter(|s| known(*s)),
                };
                if selected || failed {
                    self.owed.remove(&kind);
                }
                self.log
                    .push(format!("  player: {kind:?} is {id:?}, {selected}"));
                let of_kind = |srt: &PathBuf| {
                    let generated = srt.to_string_lossy().starts_with("/s/g");
                    generated == (kind == Kind::Generated)
                };
                let count = self.film.added.iter().filter(|(p, _)| of_kind(p)).count();
                assert!(count <= 1, "two tracks: {:?}", self.film.added);
                match kind {
                    Kind::Generated => {
                        self.events.push_back(SpeechEvent::TrackAdded { file, id });
                    }
                    Kind::Translated => self.say(TranslateEvent::TrackAdded { file, id }),
                }
                self.report();
            }
            PlayerWork::FindSource {
                file,
                session,
                track,
                ..
            } if current(file) => {
                let found = track < 10 && (self.resting || !self.random.chance(self.failures));
                let source = match found {
                    true => Ok((
                        TrackSource::Embedded { ff_index: track },
                        format!("e{track}"),
                    )),
                    false => Err("no such track".to_string()),
                };
                self.say(TranslateEvent::Source {
                    session,
                    file,
                    source,
                });
            }
            PlayerWork::FindSaved {
                file,
                track,
                mut lookup,
            } if current(file) => {
                if !self.resting && self.random.chance(self.failures) {
                    let request = lookup.request;
                    self.say(TranslateEvent::LookupAbandoned { request });
                } else {
                    lookup.source_tag = format!("e{track}");
                    self.looked_up(lookup);
                }
            }
            PlayerWork::ShowSubtitles(on) => self.hidden = !on,
            _ => {}
        }
    }

    /// Tells the state, and sometimes the tracks, as they are now; it arrives later.
    fn report(&mut self) {
        self.reports.push_back((self.film.clone(), true));
    }

    fn report_arrives(&mut self) {
        let Some((film, with_tracks)) = self.reports.pop_front() else {
            return;
        };
        if film.path != self.film.path {
            return;
        }
        let position = self.b.position;
        self.tell(Input::Playback(Playback {
            path: film.path,
            audio: film.audio,
            subtitle: film.subtitle,
            position,
        }));
        if with_tracks {
            let ids: Vec<i64> = film.added.iter().map(|(_, id)| *id).collect();
            self.tell(Input::Tracks(&with_added(&ids)));
        }
    }

    // ----- the files

    fn asks_for(&mut self, path: &'static str) {
        self.asked_for.push(path);
        self.b.file += 1;
        let file = self.b.file;
        self.in_flight.clear();
        self.tell(Input::Opening { file });
    }

    fn refused(&mut self) {
        self.asked_for.pop();
        let loading = !self.asked_for.is_empty();
        self.tell(Input::OpenRefused { loading });
    }

    fn loads(&mut self, path: Option<&'static str>) {
        self.load += 1;
        self.asked_for.clear();
        self.b.file += 1;
        let file = self.b.file;
        self.in_flight.clear();
        self.owed.clear();
        self.known.clear();
        self.asked.clear();
        self.hidden = false;
        self.reports.clear();
        self.film = Film {
            path,
            audio: path.map(|_| 1),
            subtitle: path.and(self.random.pick(&[None, Some(1)])),
            added: Vec::new(),
        };
        self.jobs
            .retain(|job| !matches!(job, PlayerWork::ShowSubtitles(_)));
        match path {
            Some(path) => {
                let media = Media {
                    path: path.into(),
                    duration: 600.0,
                    local: true,
                    speech: true,
                    tracks: tracks(),
                };
                self.tell(Input::Loaded {
                    file,
                    media,
                    loading: false,
                });
                self.report();
            }
            None => self.tell(Input::Closed { file }),
        }
    }

    // ----- the workers

    fn worker_works(&mut self) {
        if self.workers.is_empty() {
            return;
        }
        let at = self.random.below(self.workers.len());
        let worker = &mut self.workers[at];
        let session = worker.session;
        let (kind, srt) = (worker.kind, worker.srt.clone());
        let ends = worker.stopped || (worker.working && self.random.chance(25));
        if ends || (!worker.working && self.random.chance(10)) {
            let worker = self.workers.remove(at);
            let end = self.random.below(if self.resting { 2 } else { 8 });
            self.events.push_back(match kind {
                Kind::Generated => SpeechEvent::Finished {
                    session,
                    outcome: match end {
                        _ if worker.stopped => Outcome::Cancelled,
                        5 => Outcome::Declined,
                        6 | 7 => Outcome::Failed(Fail::Engine),
                        _ => Outcome::Complete,
                    },
                },
                Kind::Translated => SpeechEvent::Translate(TranslateEvent::Finished {
                    session,
                    outcome: match end {
                        _ if worker.stopped => TOutcome::Cancelled,
                        2 => TOutcome::NotReady,
                        3 => TOutcome::Declined,
                        4 => TOutcome::TooSlow,
                        5 => TOutcome::Failed(TFail::Download(Fail::Disk)),
                        6 => TOutcome::Failed(TFail::Engine),
                        _ if worker.follows && !worker.setup => TOutcome::UpTo,
                        _ => TOutcome::Complete,
                    },
                }),
            });
            return;
        }
        let begins = !worker.working;
        worker.working = !worker.setup;
        self.events.push_back(match (kind, begins) {
            (Kind::Generated, true) => SpeechEvent::Phase {
                session,
                phase: Phase::Generating,
            },
            (Kind::Generated, false) => SpeechEvent::Track {
                session,
                srt,
                language: Some("en".into()),
            },
            (Kind::Translated, true) => SpeechEvent::Translate(TranslateEvent::Phase {
                session,
                phase: TPhase::Translating,
            }),
            (Kind::Translated, false) => {
                SpeechEvent::Translate(TranslateEvent::Track { session, srt })
            }
        });
    }

    fn event_arrives(&mut self) {
        let Some(event) = self.events.pop_front() else {
            return;
        };
        let answered = |world: &mut World, kind, file: u64, id: Option<i64>| {
            let heard = world.in_flight.get(&kind).filter(|f| f.0 == file).copied();
            if let Some((_, run)) = heard {
                world.in_flight.remove(&kind);
                if id.is_some() {
                    world.known.insert(kind);
                    if run.is_some() && world.asked.get(&kind) == run.as_ref() {
                        world.asked.remove(&kind);
                    }
                }
            }
        };
        match &event {
            SpeechEvent::TrackAdded { file, id } => {
                answered(self, Kind::Generated, *file, *id);
            }
            SpeechEvent::Translate(TranslateEvent::TrackAdded { file, id }) => {
                answered(self, Kind::Translated, *file, *id);
            }
            SpeechEvent::Finished { session, .. }
            | SpeechEvent::Translate(TranslateEvent::Finished { session, .. }) => {
                self.over.insert(*session);
            }
            SpeechEvent::Track { session, .. }
                if self.current(Kind::Generated) == Some(*session) =>
            {
                let first = self.b.c.generated.latest().is_none();
                let asked = self.by_hand.take(session);
                self.produced(Kind::Generated, first, asked);
            }
            SpeechEvent::Translate(TranslateEvent::Track { session, .. })
                if self.current(Kind::Translated) == Some(*session) =>
            {
                let first = self.b.c.translated.latest().is_none();
                let theirs = self.b.c.auto.runs(*session) && self.b.c.auto.file().took_over;
                let asked = self.by_hand.take(session);
                self.produced(Kind::Translated, first && !theirs, asked);
            }
            _ => {}
        }
        self.tell(Input::Event(event));
    }

    /// A run has text. The viewer has to see it when there is no track for it yet (`first`) and when
    /// it is what they asked for (`asked`).
    fn produced(&mut self, kind: Kind, first: bool, asked: Option<u64>) {
        if let Some(session) = asked {
            self.asked.insert(kind, session);
        }
        if first || asked.is_some() {
            self.owed.insert(kind);
        }
    }

    // ----- the viewer

    /// Asks for a run, or stops the one there is.
    fn toggles(&mut self, kind: Kind) {
        let before = self.current(kind);
        self.tell(match kind {
            Kind::Generated => Input::ToggleGeneration,
            Kind::Translated => Input::ToggleTranslation,
        });
        match self.current(kind) {
            Some(session) if before.is_none() => {
                self.by_hand.insert(session);
            }
            _ => {
                self.owed.remove(&kind);
            }
        }
    }

    fn viewer_acts(&mut self) {
        if self.habits.is_empty() {
            return;
        }
        match self.random.pick(&self.habits) {
            0 | 1 => self.toggles(Kind::Generated),
            2..=4 => self.toggles(Kind::Translated),
            5 | 6 if self.film.path.is_some() => {
                let mut choices = vec![None, Some(1)];
                choices.extend(self.film.added.iter().map(|(_, id)| Some(*id)));
                let choice = self.random.pick(&choices);
                self.tell(Input::UserChoseSubtitle);
                self.owed.clear();
                self.asked.clear();
                self.film.subtitle = choice;
                self.report();
            }
            7 | 8 if self.film.path.is_some() => {
                self.film.audio = Some(self.random.pick(&[1, 2]));
                self.report();
            }
            9 => {
                let on = !self.b.settings.translate_auto;
                self.tell(Input::AutomaticOption(on));
            }
            10 if !self.b.casting => {
                self.tell(Input::StopAll);
                self.b.casting = true;
                self.report();
            }
            10 | 11 => {
                self.b.casting = false;
                self.report();
            }
            12 => self.tell(Input::DeleteModels),
            13 => self.b.panel_open = !self.b.panel_open,
            14 => self.b.position += self.random.pick(&[0.5, 8.0]),
            _ => self.report(),
        }
    }

    // ----- the whole

    fn step(&mut self) {
        match self.random.below(20) {
            0..=4 => self.event_arrives(),
            5..=8 => self.worker_works(),
            9..=11 => self.player_works(),
            12 | 13 => self.report_arrives(),
            14 if self.random.chance(self.restless) => match self.random.below(6) {
                0 | 1 => {
                    let path = self.random.pick(&FILMS);
                    self.asks_for(path);
                }
                // Also one that nobody was told of.
                2 | 3 => self.refused(),
                4 => {
                    let path = self.random.pick(&FILMS);
                    self.loads(Some(self.asked_for.last().copied().unwrap_or(path)));
                }
                _ => {
                    let gone = self.random.chance(30);
                    if gone {
                        self.loads(None);
                    }
                }
            },
            _ => self.viewer_acts(),
        }
        self.holds();
    }

    /// What holds at every moment.
    fn holds(&self) {
        for kind in [Kind::Generated, Kind::Translated] {
            if let Some(session) = self.current(kind) {
                assert!(!self.over.contains(&session), "{session} is over");
            }
            let alive = |w: &&Worker| w.kind == kind && !self.over.contains(&w.session);
            for worker in self.workers.iter().filter(alive) {
                assert_eq!(self.current(kind), Some(worker.session), "forgotten");
                assert_eq!(worker.load, self.load, "it outlives its file");
            }
        }
    }

    /// Lets everything that is under way come to its end.
    fn rests(&mut self) {
        self.resting = true;
        self.b.casting = false;
        while !self.asked_for.is_empty() {
            self.refused();
        }
        self.report();
        for _ in 0..4000 {
            if self.events.is_empty()
                && self.jobs.is_empty()
                && self.reports.is_empty()
                && self.workers.is_empty()
            {
                return;
            }
            self.event_arrives();
            self.player_works();
            self.report_arrives();
            self.worker_works();
            self.holds();
        }
        panic!("it never comes to rest");
    }

    fn rested(&self) {
        let c = &self.b.c;
        for kind in [Kind::Generated, Kind::Translated] {
            assert_eq!(self.current(kind), None, "{kind:?} never ends");
        }
        assert!(self.owed.is_empty(), "never shown: {:?}", self.owed);
        assert!(!self.hidden, "the subtitles stay hidden");
        assert!(!c.working && !c.loading && c.deleting == Deleting::No);
        assert!(!c.generated.adding() && !c.translated.adding());
        assert!(c.looking_up.is_none() && c.auto.at_rest());
        if self.film.path.is_some() {
            assert_eq!(c.now.subtitle, self.film.subtitle);
            let ids = |kind| match kind {
                Kind::Generated => c.generated.id(),
                Kind::Translated => c.translated.id(),
            };
            for (srt, id) in &self.film.added {
                let known = [Kind::Generated, Kind::Translated].map(ids);
                assert!(known.contains(&Some(*id)), "{srt:?} is nobody's");
            }
        }
    }
}

fn kind_of(title: &TrackTitle) -> Kind {
    match title {
        TrackTitle::Generated(_) => Kind::Generated,
        TrackTitle::Translated(_) => Kind::Translated,
    }
}

fn play(seed: u64, aloud: bool) {
    let mut world = World::new(seed);
    let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.loads(Some(FILMS[0]));
        for _ in 0..STEPS {
            world.step();
        }
        world.rests();
        world.rested();
    }));
    if aloud {
        println!("{}", world.log.join("\n"));
    }
    if let Err(why) = played {
        eprintln!("seed {seed}");
        std::panic::resume_unwind(why);
    }
}

#[test]
fn whatever_the_order_every_run_ends_and_every_text_is_shown() {
    let given = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    if let Some(seed) = given("LANTERNA_SPEECH_SEED") {
        return play(seed, true);
    }
    for seed in 0..given("LANTERNA_SPEECH_SEEDS").unwrap_or(SEEDS) {
        play(seed, false);
    }
}
