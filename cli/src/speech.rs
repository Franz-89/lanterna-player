//! What `subtitles` and `transcribe` share: the speech of each file recognized, and translated
//! when asked, over the runs of core; then the file the command makes of it.

mod measures;
mod platform;

use std::io::{self, BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use lanterna_core::common::is_writable;
use lanterna_core::convert::{self, MediaFacts, Reader};
use lanterna_core::media::tracks::{Track, TrackKind, TrackPrefs, choose_tracks};
use lanterna_core::settings::Settings;
use lanterna_core::speech::SubtitleCache;
use lanterna_core::speech::catalog::{self, Component};
use lanterna_core::speech::generation::lookup_generation_cache;
use lanterna_core::speech::lang;
use lanterna_core::speech::platform::{Platform, Sentence};
use lanterna_core::speech::request::{Caller, RecognitionRequest, TranslationRequest, Verdicts};
use lanterna_core::speech::run::{
    AskKind, Fail, Outcome, Phase, Question, Source, SpeechEvent, TFail, TOutcome, TPhase,
    TranslateEvent, rounded_speed,
};
use lanterna_core::speech::runner::Runner;
use lanterna_core::subtitles::sidecar::{self, Placed};
use lanterna_core::transcript::controller::MAX_LINE;
use serde_json::{Value, json};

use self::measures::Measures;
use self::platform::CliPlatform;
use crate::args::{Common, Speech};
use crate::dirs::Dirs;
use crate::output::Output;
use crate::{DONE, FAILED, Host, STOPPED, USAGE, awake, files, mpv, sandbox, stop};

/// How often the stop flag is looked at while a run is waited for.
const POLL: Duration = Duration::from_millis(100);
/// The longest a stopped run is waited for, so that its server is gone before the command ends.
const STOP_LIMIT: Duration = Duration::from_secs(30);

/// How the recognized lines are shaped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lines {
    /// Those of film subtitles.
    Subtitles,
    /// Whole phrases, as in the transcript of a song.
    Phrases,
}

/// What a command makes of the speech of each file.
pub trait Product {
    const LINES: Lines;
    /// The extension of the files written.
    fn extension(&self) -> &'static str;
    /// The content of the file, from the cache entry of the recognition and of the translation.
    fn content(&self, heard: &Heard) -> io::Result<Vec<u8>>;
}

/// The speech of a file, as cache entries.
pub struct Heard {
    pub srt: PathBuf,
    /// The language spoken, when it is known.
    pub language: Option<String>,
    pub translated: Option<PathBuf>,
}

/// Why a file gave nothing.
struct Failure {
    /// A word for `--json`.
    reason: &'static str,
    message: String,
}

impl Failure {
    fn new(reason: &'static str, message: impl Into<String>) -> Failure {
        Failure {
            reason,
            message: message.into(),
        }
    }

    fn stopped() -> Failure {
        Failure::new("stopped", "stopped")
    }

    fn is_stopped(&self) -> bool {
        self.reason == "stopped"
    }
}

/// A file made, for the list of the results.
struct Made {
    source: PathBuf,
    output: PathBuf,
    language: String,
    translated_from: Option<String>,
}

/// Runs a speech command over its files and gives the exit code.
pub fn run<P: Product>(
    product: &P,
    args: &Speech,
    common: &Common,
    host: &Host,
    out: &mut Output,
) -> i32 {
    let given = files::written(&args.files);
    let missing: Vec<&PathBuf> = given.iter().filter(|file| !file.exists()).collect();
    if !missing.is_empty() {
        for file in missing {
            out.message(&format!("lanterna: no such file: {}", file.display()));
        }
        return USAGE;
    }
    let given = files::once(given);
    // A sandbox refuses in words of its own, said once and before long work.
    if let Some(refusal) = refused_by_the_sandbox(args, &given) {
        return nothing_made(out, "sandbox", &refusal.message);
    }
    if let Some(folder) = &args.out
        && let Err(e) = std::fs::create_dir_all(folder).and_then(|()| probe(folder))
    {
        let message = format!("cannot write in {}: {e}", folder.display());
        return nothing_made(out, "out_folder", &message);
    }
    let stop = stop::on_ctrl_c();
    let _awake = awake::hold();
    let mut engines = match Engines::new(common, host, stop) {
        Ok(engines) => engines,
        Err(e) => return nothing_made(out, "libmpv", &e),
    };
    let mut made = Vec::new();
    let mut failed: Vec<(PathBuf, Failure)> = Vec::new();
    let mut code = DONE;
    for (i, file) in given.iter().enumerate() {
        if engines.stop.load(Ordering::SeqCst) {
            break;
        }
        engines.label = format!("{}/{} {}", i + 1, given.len(), name_of(file));
        match one(product, &mut engines, args, file, out) {
            Ok(Some(result)) => {
                out.path(&result.output);
                made.push(result);
            }
            Ok(None) => out.message(&format!(
                "lanterna: {}: no speech was found, no file written",
                file.display()
            )),
            Err(failure) if failure.is_stopped() => break,
            Err(failure) => {
                out.message(&format!(
                    "lanterna: {}: {}",
                    file.display(),
                    failure.message
                ));
                code = FAILED;
                failed.push((file.clone(), failure));
            }
        }
    }
    out.clear_progress();
    if engines.stop.load(Ordering::SeqCst) {
        out.message("lanterna: stopped");
        code = STOPPED;
    }
    out.document(&document(&made, &failed));
    code
}

/// Ends a command that could do nothing with any of its files, for one reason of its own.
fn nothing_made(out: &mut Output, reason: &str, message: &str) -> i32 {
    // The words of the sandbox come with the name already.
    let message = message.strip_prefix("lanterna: ").unwrap_or(message);
    out.message(&format!("lanterna: {message}"));
    out.document(&json!({
        "files": [],
        "failed": [{"source": null, "reason": reason, "message": message}],
    }));
    FAILED
}

/// What a Flatpak says of the folders the new files would go to.
fn refused_by_the_sandbox(args: &Speech, files: &[PathBuf]) -> Option<sandbox::Refusal> {
    let whole = |path: &Path| std::path::absolute(path).ok();
    let folders: Vec<PathBuf> = match &args.out {
        Some(folder) => whole(folder).into_iter().collect(),
        None => files
            .iter()
            .filter_map(|file| Some(whole(file)?.parent()?.to_path_buf()))
            .collect(),
    };
    sandbox::refusal(folders.iter().map(PathBuf::as_path))
}

fn name_of(file: &Path) -> String {
    file.file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// The whole path, as in the document of every command: a script may not know where this one ran.
fn whole(path: &Path) -> String {
    let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    whole.to_string_lossy().into_owned()
}

fn document(made: &[Made], failed: &[(PathBuf, Failure)]) -> Value {
    let files: Vec<Value> = made
        .iter()
        .map(|made| {
            json!({
                "source": whole(&made.source),
                "output": whole(&made.output),
                "language": made.language,
                "translated_from": made.translated_from,
            })
        })
        .collect();
    let failed: Vec<Value> = failed
        .iter()
        .map(|(source, failure)| {
            json!({
                "source": whole(source),
                "reason": failure.reason,
                "message": failure.message,
            })
        })
        .collect();
    json!({ "files": files, "failed": failed })
}

/// Makes sure a file can be made in `folder`, before minutes of recognition.
fn probe(folder: &Path) -> io::Result<()> {
    if !is_writable(folder) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // Windows says so only when a file is made.
    try_name(&folder.join(format!(".lanterna-{}.tmp", std::process::id())))
}

/// Makes the file `path` and takes it away; one that is there already is left as it is.
fn try_name(path: &Path) -> io::Result<()> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Makes sure the folder of `target` takes the file to be made for it, under a name as long as the
/// longest it can get: that of the temporary file it is written to first.
fn room_for<P: Product>(product: &P, args: &Speech, target: &Path) -> Result<(), Failure> {
    // The language of the name is known only after the recognition when neither is given.
    let language = args
        .translate
        .or(args.language.as_deref())
        .and_then(sidecar::file_language)
        .unwrap_or_else(|| "haw".to_owned());
    let folder = match target.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let tried = sidecar::candidate_as(target, &language, product.extension(), 1)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
        .and_then(|name| {
            let mut name = name.into_os_string();
            name.push(format!(".{}-999.tmp", std::process::id()));
            if args.out.is_none() && !is_writable(folder) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            try_name(Path::new(&name))
        });
    tried.map_err(|e| {
        if e.kind() == io::ErrorKind::InvalidFilename {
            return Failure::new("name", "its name is too long for the file to be made");
        }
        let advice = match args.out {
            Some(_) => "",
            None => " (choose another folder with --out)",
        };
        let message = format!("cannot write in {}: {e}{advice}", folder.display());
        Failure::new("write", message)
    })
}

/// The speech of `file`, written as `product` makes it. `None` when nobody speaks.
fn one<P: Product>(
    product: &P,
    engines: &mut Engines,
    args: &Speech,
    file: &Path,
    out: &mut Output,
) -> Result<Option<Made>, Failure> {
    if file.is_dir() {
        return Err(Failure::new("folder", "it is a folder"));
    }
    // Where the file goes, and the name it takes there.
    let target = match &args.out {
        Some(folder) => folder.join(file.file_name().unwrap_or_default()),
        None => file.to_path_buf(),
    };
    room_for(product, args, &target)?;
    let Some(heard) = engines.hear(args, file, P::LINES, out)? else {
        return Ok(None);
    };
    let spoken = heard.language.as_deref().and_then(sidecar::file_language);
    let language = match args.translate {
        Some(target) => sidecar::file_language(target),
        None => spoken.clone(),
    };
    // Nothing was sure of the language: the code for that.
    let language = language.unwrap_or_else(|| "und".to_owned());
    let bytes = product
        .content(&heard)
        .map_err(|e| Failure::new("read", format!("cannot read the text just made: {e}")))?;
    if engines.stop.load(Ordering::SeqCst) {
        return Err(Failure::stopped());
    }
    let placed = sidecar::write_as(&bytes, &target, &language, product.extension())
        .map_err(|e| Failure::new("write", format!("cannot write the file: {e}")))?;
    let (Placed::Written(output) | Placed::Reused(output)) = placed;
    Ok(Some(Made {
        source: file.to_path_buf(),
        output,
        language,
        translated_from: spoken.filter(|_| heard.translated.is_some()),
    }))
}

/// What a run ended with.
struct Ran {
    srt: Option<PathBuf>,
    /// Up to where a translation covers the file from its start, in seconds.
    covered: f64,
}

/// The runs of a command and what they need, kept from file to file.
struct Engines {
    runner: Runner<CliPlatform>,
    platform: Arc<CliPlatform>,
    events: Receiver<SpeechEvent>,
    reader: Reader,
    settings: Settings,
    measures: Measures,
    stop: Arc<AtomicBool>,
    /// Downloads are accepted without asking.
    yes: bool,
    /// A download was refused: it is not asked about again.
    refused: bool,
    /// The parts of the downloads accepted before the work began, by their ids.
    agreed: Vec<&'static str>,
    /// What the last question with nothing to choose said.
    notice: Option<String>,
    session: u64,
    /// Which file is at work, at the head of the progress line.
    label: String,
}

impl Engines {
    fn new(common: &Common, host: &Host, stop: Arc<AtomicBool>) -> Result<Engines, String> {
        let dirs = Dirs::of(common.profile_dir.as_deref());
        let (settings, _) = Settings::load_without_writing(&dirs.config, None);
        let lib = mpv::load(&host.libmpv)
            .map_err(|e| format!("cannot load {}: {e}", host.libmpv.display()))?;
        let reader = Reader::new(&lib).map_err(|e| format!("cannot start libmpv: {e:?}"))?;
        let (sender, events) = channel();
        let platform = Arc::new(CliPlatform::new(sender, host.ffmpeg.clone()));
        Ok(Engines {
            runner: Runner::new(Arc::clone(&platform), dirs.speech()),
            platform,
            events,
            reader,
            settings,
            measures: Measures::load(&dirs.data),
            stop,
            yes: common.yes,
            refused: false,
            agreed: Vec::new(),
            notice: None,
            session: 0,
            label: String::new(),
        })
    }

    fn check_stop(&self) -> Result<(), Failure> {
        if self.stop.load(Ordering::SeqCst) {
            Err(Failure::stopped())
        } else {
            Ok(())
        }
    }

    /// The speech of `file`, from the cache or recognized now, translated when asked.
    fn hear(
        &mut self,
        args: &Speech,
        file: &Path,
        lines: Lines,
        out: &mut Output,
    ) -> Result<Option<Heard>, Failure> {
        let media = std::path::absolute(file)
            .map_err(|e| Failure::new("read", format!("cannot read it: {e}")))?;
        let facts = self.reader.media(&media, &self.stop).map_err(|e| match e {
            convert::Failure::Cancelled => Failure::stopped(),
            convert::Failure::Missing => Failure::new("read", "it is not there"),
            convert::Failure::Refused(convert::Refusal::NotMedia) => {
                Failure::new("unreadable", "it is not a video or audio file")
            }
            convert::Failure::Stalled => {
                Failure::new("unreadable", "it stopped answering while it was read")
            }
            e => Failure::new("unreadable", format!("cannot read it: {e:?}")),
        })?;
        // A run over a file of unknown length never ends.
        let Some(duration) = facts.media.duration else {
            return Err(Failure::new("duration", "its duration cannot be read"));
        };
        let audio_index = self.audio_track(&facts, args.track)?;
        // As in the app: the transcript of a video and the subtitles of a song have entries of
        // their own, the other two share the app's.
        let variant = match (lines, facts.media.video.is_some()) {
            (Lines::Subtitles, false) => Some("subtitles"),
            (Lines::Phrases, true) => Some("phrases"),
            _ => None,
        };
        let caller = match lines {
            Lines::Subtitles => lanterna_core::subtitles::caller(false),
            Lines::Phrases => lanterna_core::transcript::caller(),
        };
        let spoken = args.language.as_deref();
        let subtitles = self.runner.dirs().subtitles.clone();
        let cached =
            lookup_generation_cache(&subtitles, &media, audio_index, spoken, variant, duration)
                .filter(|cached| cached.complete);
        let srt = match cached {
            Some(cached) => cached.srt,
            None => {
                if args
                    .translate
                    .is_some_and(|target| !said_in(target, spoken))
                {
                    self.agree_on_all(&caller, out)?;
                }
                self.session += 1;
                let request = RecognitionRequest {
                    session: self.session,
                    media: media.clone(),
                    duration,
                    audio_index,
                    choice: self.settings.speech_model,
                    turbo_rtf: self.settings.speech_turbo_rtf.or(self.measures.turbo_rtf),
                    language: args.language.clone(),
                    max_line: (lines == Lines::Phrases).then_some(MAX_LINE),
                    variant,
                };
                self.runner.recognise(request, caller.clone());
                self.wait(false, out)?.srt
            }
        };
        let Some(srt) = srt else {
            return Ok(None);
        };
        let key = srt
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let entry = SubtitleCache::open(&subtitles, &key, &media);
        let language = args.language.clone().or_else(|| {
            let heard = entry.language().or_else(|| entry.heard_language())?;
            // The server names some languages in full.
            Some(lang::whisper_code(heard).map_or_else(|| heard.to_owned(), str::to_owned))
        });
        let translated = self.translate(args, &media, duration, key, &language, caller, out)?;
        Ok(Some(Heard {
            srt,
            language,
            translated,
        }))
    }

    /// The translation of the entry `key`; `None` when none is asked, or the speech is in the
    /// target already.
    #[allow(clippy::too_many_arguments)]
    fn translate(
        &mut self,
        args: &Speech,
        media: &Path,
        duration: f64,
        key: String,
        spoken: &Option<String>,
        caller: Caller,
        out: &mut Output,
    ) -> Result<Option<PathBuf>, Failure> {
        let Some(target) = args.translate else {
            return Ok(None);
        };
        if said_in(target, spoken.as_deref()) {
            return Ok(None);
        }
        self.check_stop()?;
        self.session += 1;
        self.notice = None;
        let request = TranslationRequest {
            session: self.session,
            silent: false,
            setup_only: false,
            force_calibration: false,
            choice: self.settings.translation_choice,
            verdicts: self.verdicts(),
            media: media.to_path_buf(),
            duration,
            source: Source::Generated { key: key.clone() },
            source_tag: key,
            target: target.to_owned(),
            target_name: lang::english_name(target).unwrap_or_default().to_owned(),
        };
        self.runner.translate(request, caller);
        let ran = self.wait(true, out)?;
        match ran.srt {
            Some(srt) => Ok(Some(srt)),
            None => Err(Failure::new("translation", "the translation gave no lines")),
        }
    }

    fn verdicts(&self) -> Verdicts {
        Verdicts {
            saved: self
                .settings
                .translation_cpu_check
                .clone()
                .or_else(|| self.measures.cpu_check.clone()),
            session: None,
        }
    }

    /// Asks at once about all that a recognition and the translation after it would download, so
    /// that the bigger part is known before the first is accepted. The runs then find their answer
    /// ready. Nothing is asked when the translation lacks nothing: the recognition asks by itself.
    /// Nor when nobody can answer and the recognition can go on: the speech may turn out to be in the
    /// target already, and a script would fail for a download it does not need.
    fn agree_on_all(&mut self, caller: &Caller, out: &mut Output) -> Result<(), Failure> {
        let translation = self
            .runner
            .translation_downloads(self.settings.translation_choice, &self.verdicts());
        let rtf = self.settings.speech_turbo_rtf.or(self.measures.turbo_rtf);
        let speech = self
            .runner
            .recognition_downloads(self.settings.speech_model, rtf);
        let all: Vec<&Component> = speech.iter().chain(&translation).copied().collect();
        let known = |c: &&Component| c.is_pinned();
        if translation.is_empty()
            || !all.iter().all(known)
            || all.iter().all(|c| self.agreed.contains(&c.id))
        {
            return Ok(());
        }
        if speech.is_empty() && !self.yes && !can_ask() {
            return Ok(());
        }
        let folder = &self.runner.dirs().models;
        let mut text = String::new();
        if !speech.is_empty() {
            text = self.platform.text(Sentence::ConfirmRecognition {
                question: caller.confirm_recognition,
                components: &speech,
                folder,
            });
            text.push_str("\n\n");
        }
        text.push_str(&self.platform.text(Sentence::ConfirmTranslation {
            question: caller.confirm_translation,
            components: &translation,
            folder,
        }));
        if !speech.is_empty() {
            let total = catalog::megabytes(catalog::total_bytes(&all));
            text.push_str(&format!("\n\nTogether: {total} MB."));
        }
        text.push_str(
            "\nThe part for the translation is downloaded only if the speech is in another language.",
        );
        if !self.refused && self.accepts(&text, out) {
            self.agreed.extend(all.iter().map(|c| c.id));
            return Ok(());
        }
        self.check_stop()?;
        self.refused = true;
        Err(self.declined())
    }

    /// The audio track `asked`, counted from 1, or the one the player would play.
    fn audio_track(&self, facts: &MediaFacts, asked: Option<u32>) -> Result<u32, Failure> {
        let tracks = facts.media.audio.len();
        if tracks == 0 {
            return Err(Failure::new("sound", "it has no sound"));
        }
        if let Some(asked) = asked {
            return match usize::try_from(asked) {
                Ok(asked) if asked <= tracks => Ok(asked as u32 - 1),
                _ => Err(Failure::new(
                    "track",
                    format!("there is no audio track {asked}: it has {tracks}"),
                )),
            };
        }
        let audio: Vec<Track> = facts
            .media
            .audio
            .iter()
            .enumerate()
            .map(|(i, stream)| Track {
                id: stream.id,
                kind: TrackKind::Audio,
                title: None,
                lang: facts.audio.get(i).and_then(|a| a.language.clone()),
                codec: None,
                default: stream.default,
                forced: false,
                external: false,
                albumart: false,
                image: false,
            })
            .collect();
        let prefs = TrackPrefs {
            audio_languages: self.settings.audio_languages.clone(),
            subtitle_languages: self.settings.subtitle_languages.clone(),
            subtitle_mode: self.settings.subtitle_mode,
        };
        let chosen = choose_tracks(&audio, &prefs).audio;
        let index = audio.iter().position(|t| Some(t.id) == chosen);
        Ok(index.unwrap_or(0) as u32)
    }

    /// Follows the run just started to its end, showing where it is and answering what it asks.
    fn wait(&mut self, translation: bool, out: &mut Output) -> Result<Ran, Failure> {
        let session = self.session;
        let mut ran = Ran {
            srt: None,
            covered: 0.0,
        };
        let mut phase = "preparing";
        let mut downloading = false;
        let mut stopping: Option<Instant> = None;
        loop {
            if stopping.is_none() && self.stop.load(Ordering::SeqCst) {
                stopping = Some(Instant::now());
                self.runner.stop_recognition();
                self.runner.stop_translation();
            }
            if stopping.is_some_and(|since| since.elapsed() > STOP_LIMIT) {
                return Err(Failure::stopped());
            }
            let event = match self.events.recv_timeout(POLL) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::new("internal", "the run was lost"));
                }
            };
            let mut percent = None;
            match event {
                SpeechEvent::Ask {
                    session: of,
                    question,
                } if of == session && question.translation == translation => {
                    let yes = stopping.is_none() && self.consent(&question, out);
                    question.answer(yes);
                }
                SpeechEvent::Phase {
                    session: of,
                    phase: now,
                } if !translation && of == session => {
                    downloading = matches!(now, Phase::Downloading(_));
                    phase = match now {
                        Phase::Preparing => "preparing",
                        Phase::Downloading(_) => "downloading",
                        Phase::Generating | Phase::Waiting => "recognising",
                    };
                    percent = Some(0);
                }
                SpeechEvent::Progress {
                    session: of,
                    percent: now,
                } if !translation && of == session => percent = Some(now),
                SpeechEvent::Track {
                    session: of, srt, ..
                } if !translation && of == session => ran.srt = Some(srt),
                SpeechEvent::Measured { rtf, .. } => {
                    self.measures.turbo_rtf = Some(rounded_speed(rtf));
                    self.save_measures(out);
                }
                SpeechEvent::Finished {
                    session: of,
                    outcome,
                } if !translation && of == session => {
                    self.check_stop()?;
                    return match outcome {
                        Outcome::Complete => Ok(ran),
                        Outcome::Cancelled => Err(Failure::stopped()),
                        Outcome::Declined => Err(self.declined()),
                        Outcome::Failed(fail) => Err(Failure::new("recognition", said(fail))),
                    };
                }
                SpeechEvent::Translate(event) if translation => match event {
                    TranslateEvent::Phase {
                        session: of,
                        phase: now,
                    } if of == session => {
                        downloading = now == TPhase::Downloading;
                        phase = match now {
                            TPhase::Preparing => "preparing",
                            TPhase::Downloading => "downloading",
                            TPhase::Starting => "starting the translation model",
                            TPhase::Translating | TPhase::Waiting => "translating",
                        };
                        percent = Some(0);
                    }
                    TranslateEvent::Progress {
                        session: of,
                        percent: now,
                    } if of == session => percent = Some(now),
                    TranslateEvent::Calibrating { session: of } if of == session => {
                        phase = "checking the processor";
                        percent = Some(0);
                    }
                    TranslateEvent::Calibrated {
                        check: Some(check),
                        persist: true,
                        ..
                    } => {
                        self.measures.cpu_check = Some(check);
                        self.save_measures(out);
                    }
                    TranslateEvent::Covered {
                        session: of,
                        ranges,
                    } if of == session => {
                        ran.covered = ranges
                            .first()
                            .filter(|range| range.0 < 1.0)
                            .map_or(0.0, |range| range.1);
                    }
                    TranslateEvent::Track { session: of, srt } if of == session => {
                        ran.srt = Some(srt);
                    }
                    TranslateEvent::Finished {
                        session: of,
                        outcome,
                    } if of == session => {
                        self.check_stop()?;
                        return match outcome {
                            TOutcome::Complete => Ok(ran),
                            TOutcome::Cancelled => Err(Failure::stopped()),
                            TOutcome::Declined | TOutcome::NotReady => Err(self.declined()),
                            TOutcome::TooSlow => Err(Failure::new(
                                "translation",
                                "this computer is too slow to translate",
                            )),
                            TOutcome::UpTo => Err(Failure::new(
                                "translation",
                                format!("translated only up to {}", clock(ran.covered)),
                            )),
                            TOutcome::Failed(fail) => {
                                Err(Failure::new("translation", said_of(fail)))
                            }
                        };
                    }
                    _ => {}
                },
                _ => {}
            }
            if let Some(percent) = percent {
                let total = catalog::megabytes(self.platform.download_bytes());
                let at = if downloading {
                    format!("{} of {total} MB", total * u64::from(percent) / 100)
                } else {
                    format!("{percent}%")
                };
                out.progress(&format!("{}: {phase} {at}", self.label));
            }
        }
    }

    fn declined(&mut self) -> Failure {
        if self.refused {
            Failure::new("declined", "nothing was downloaded")
        } else {
            let notice = self.notice.take();
            Failure::new(
                "declined",
                notice.unwrap_or_else(|| "it cannot be translated now".to_owned()),
            )
        }
    }

    fn save_measures(&self, out: &mut Output) {
        if let Err(e) = self.measures.save() {
            out.message(&format!("lanterna: cannot keep what was measured: {e}"));
        }
    }

    /// Answers a question of a run.
    fn consent(&mut self, question: &Question, out: &mut Output) -> bool {
        match question.kind {
            // The model stays: nothing is deleted from the command line.
            AskKind::DeleteKeep => {
                out.message(&question.text);
                false
            }
            // Nothing to choose: it says why the run cannot go on, which the failure repeats.
            AskKind::Ok => {
                self.notice = Some(question.text.clone());
                true
            }
            AskKind::Download if self.refused => false,
            // Answered with the rest, before the work began.
            AskKind::Download if covered(&self.agreed, &self.platform.parts()) => true,
            AskKind::Download => {
                let yes = self.accepts(&question.text, out);
                self.refused = !yes;
                yes
            }
        }
    }

    /// Whether the user wants the download that `text` tells of.
    fn accepts(&self, text: &str, out: &mut Output) -> bool {
        if self.yes {
            if !out.quiet {
                out.message(text);
            }
            return true;
        }
        out.message(text);
        if can_ask() {
            out.message("Download now? [y/N]");
            return self.typed_yes();
        }
        out.message(
            "lanterna: nothing was downloaded. Run the command again with --yes to download.",
        );
        false
    }

    /// Reads the answer typed on the terminal; no when the command is stopped meanwhile.
    fn typed_yes(&self) -> bool {
        let (sender, line) = channel();
        std::thread::spawn(move || {
            let mut answer = String::new();
            let read = io::stdin().lock().read_line(&mut answer);
            let _ = sender.send(read.map(|_| answer));
        });
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            match line.recv_timeout(POLL) {
                Ok(answer) => {
                    return answer.is_ok_and(|answer| {
                        matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
                    });
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }
}

/// Whether somebody is at the terminal to answer a question.
fn can_ask() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// Whether all of `parts`, of which there are some, were accepted.
fn covered(agreed: &[&str], parts: &[&str]) -> bool {
    !parts.is_empty() && parts.iter().all(|part| agreed.contains(part))
}

/// Whether the speech is known to be in the language `target` already.
fn said_in(target: &str, spoken: Option<&str>) -> bool {
    spoken.is_some_and(|spoken| lang::is_same_language(spoken, target))
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn said(fail: Fail) -> &'static str {
    match fail {
        Fail::Network => "the download failed: check the connection",
        Fail::Corrupt => "a downloaded file was damaged: try again",
        Fail::Disk => "the disk refused a file: is there room?",
        Fail::Extract => "a downloaded engine could not be unpacked",
        Fail::Unavailable => "there is no engine for this computer",
        Fail::Engine => "the engine did not start, or kept failing",
        Fail::MissingFfmpeg => "ffmpeg was not found",
        Fail::Unknown => "the speech could not be read",
    }
}

fn said_of(fail: TFail) -> &'static str {
    match fail {
        TFail::Download(fail) => said(fail),
        TFail::Engine => "the translation engine did not start, or kept failing",
        TFail::Service(_) => "the translation engine gave no usable answer",
        TFail::Source => "the text to translate cannot be read",
        TFail::MissingFfmpeg => "ffmpeg was not found",
        TFail::Unknown => "the translation failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_accepted_is_not_asked_about_again() {
        let agreed = ["engine", "model"];
        assert!(covered(&agreed, &["model"]));
        assert!(covered(&agreed, &["engine", "model"]));
        assert!(!covered(&agreed, &["engine", "another model"]));
        assert!(!covered(&agreed, &[]), "nothing is known of the question");
        assert!(!covered(&[], &["model"]));
    }

    #[test]
    fn a_translation_into_the_language_spoken_is_none() {
        assert!(said_in("it", Some("it")));
        assert!(!said_in("it", Some("en")));
        assert!(!said_in("it", None), "not known before the recognition");
    }
}
