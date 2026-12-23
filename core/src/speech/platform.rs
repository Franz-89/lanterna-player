//! What the speech runs need from an application: starting a child process that cannot outlive it,
//! the facts of the hardware, a question to the user, a sentence in the interface language, a
//! download and an unpacked archive. Everything else about a run is in [`super::worker`] and
//! [`super::translate_worker`].

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::catalog::Component;
use super::events::{ReplySender, await_reply};
use super::hardware::Reading;
use super::install::{self, InstallBackend, InstallError, InstallRequest, Part, unpack_into};
use super::model_policy::{Capacity, TranslationPolicy, Why};
use super::process::{
    ChunkRequest, ExtractError, ManagedChild, ServerLaunch, extract_chunk_cancellable,
};
use super::run::{AskKind, Question, SpeechEvent};
use super::runtime::{self, Resolution, RuntimeKind};
use crate::common::download::{FetchError, remove_stale_parts, sha256_file};

/// A sentence a run shows; the application words it in the interface language.
#[derive(Debug, Clone, Copy)]
pub enum Sentence<'a> {
    /// The question before the download of the recognition: the parts, the total and the folder.
    ConfirmRecognition {
        components: &'a [&'static Component],
        folder: &'a Path,
    },
    /// The question before the download of the translation; it also says that the old model goes when
    /// there is one on the disk.
    ConfirmTranslation {
        components: &'a [&'static Component],
        folder: &'a Path,
    },
    /// There is no translation engine for this computer, and none that can be downloaded.
    NoTranslationEngine,
    /// The hardware (`capacity`) cannot run the translation, and why.
    CannotTranslate { why: Why, capacity: Capacity },
    /// The processor check took `secs` against `limit`: offers to delete the model.
    TooSlow {
        secs: f64,
        limit: f64,
        model_bytes: u64,
    },
}

/// A question of the run `session` (of a translation or of a generation).
#[derive(Debug, Clone)]
pub struct Ask {
    pub session: u64,
    pub translation: bool,
    pub kind: AskKind,
    pub text: String,
}

/// The questions of the runs that wait for their answer. An application is one window.
static OPEN_QUESTIONS: AtomicUsize = AtomicUsize::new(0);

/// Whether a run waits for the answer to a question.
pub(super) fn question_open() -> bool {
    OPEN_QUESTIONS.load(Ordering::SeqCst) > 0
}

/// Every question of a run goes through here, wherever the application shows it.
pub(super) fn ask_user(platform: &impl Platform, ask: Ask, stop: &Arc<AtomicBool>) -> bool {
    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            OPEN_QUESTIONS.fetch_sub(1, Ordering::SeqCst);
        }
    }
    OPEN_QUESTIONS.fetch_add(1, Ordering::SeqCst);
    let _open = Open;
    platform.ask(ask, stop)
}

/// One application, as the speech runs see it. Every method is called on a worker thread.
pub trait Platform: Send + Sync + 'static {
    /// A server process tied to the application (see [`super::process::TiedChild`]).
    type Server: ManagedChild;

    /// Where a translation model may run on this system.
    const TRANSLATION_POLICY: TranslationPolicy;

    /// Hands an event to the window and wakes it.
    fn send(&self, event: SpeechEvent);

    /// The words of `sentence` in the interface language.
    fn text(&self, sentence: Sentence) -> String;

    /// Asks the user and waits for the answer. A run that is stopped meanwhile gets "no" at once and
    /// its question goes away. By default the question goes to the window as
    /// [`SpeechEvent::Ask`]; an application whose dialogs run on the calling thread shows it here.
    fn ask(&self, ask: Ask, stop: &Arc<AtomicBool>) -> bool {
        let (reply, answer) = ReplySender::channel();
        self.send(SpeechEvent::Ask {
            session: ask.session,
            question: Question {
                text: ask.text,
                kind: ask.kind,
                translation: ask.translation,
                reply,
            },
        });
        await_reply(answer, stop)
    }

    /// Starts a server that ends with the application, a crash of it included.
    fn start_server(&self, launch: &ServerLaunch) -> io::Result<Self::Server>;

    /// Starts a tool that lives for a moment (ffmpeg), without a window of its own.
    fn start_tool(&self, command: &mut Command) -> io::Result<Child>;

    /// Cuts a chunk of audio out of the file with ffmpeg, which is killed as soon as `stop` is set.
    fn extract_chunk(
        &self,
        request: &ChunkRequest,
        stop: &AtomicBool,
    ) -> Result<Vec<u8>, ExtractError> {
        extract_chunk_cancellable(request, stop, |command| self.start_tool(command))
    }

    /// Which engine to run, or which component to download for it.
    fn engine(&self, kind: RuntimeKind, models: &Path) -> Resolution {
        runtime::resolve_runtime_here(models, kind)
    }

    /// The graphics card and the processor. May load the graphics driver and take a while.
    fn hardware(&self) -> Reading;

    /// The `ffmpeg` to use; `None` when there is none.
    fn ffmpeg(&self) -> Option<PathBuf>;

    /// The memory the system can give a program now, in bytes.
    fn available_ram(&self) -> u64;

    /// Downloads a pinned component to `dest` and checks its size and hash. `progress(bytes so far)`
    /// returning false cancels.
    fn fetch(
        &self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), FetchError>;

    /// The bytes still free on the volume that holds `root`; `None` when unknown (nothing is refused).
    fn free_space(&self, root: &Path) -> Option<u64> {
        crate::common::util::free_space(root)
    }

    /// Unpacks `archive` into the empty folder `staging`.
    fn unpack(&self, archive: &Path, staging: &Path) -> Result<(), String> {
        run_tar(Command::new("tar"), archive, staging)
    }

    /// The archive of `component` was unpacked into `target`.
    fn unpacked(&self, _component: &Component, _target: &Path) {}
}

/// Runs `tar` (GNU or BSD, which find out the compression by themselves) to unpack `archive` into
/// `staging`.
pub fn run_tar(mut tar: Command, archive: &Path, staging: &Path) -> Result<(), String> {
    let status = tar
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(staging)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run tar: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("tar failed ({status})"))
    }
}

/// The installation of the components through a platform.
struct Installer<'a, P>(&'a P);

impl<P: Platform> InstallBackend for Installer<'_, P> {
    fn remove_stale_parts(&mut self, root: &Path, older_than: Duration) -> usize {
        remove_stale_parts(root, older_than)
    }

    fn fetch(
        &mut self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), InstallError> {
        self.0.fetch(component, dest, progress).map_err(|e| {
            log::warn!("speech: download failed: {e:?}");
            match e {
                FetchError::Cancelled => InstallError::Cancelled,
                FetchError::Network(_) => InstallError::Network,
                FetchError::Disk(_) => InstallError::Disk,
                FetchError::Corrupt => InstallError::Corrupt,
            }
        })
    }

    fn free_space(&mut self, root: &Path) -> Option<u64> {
        self.0.free_space(root)
    }

    fn unpack(
        &mut self,
        archive: &Path,
        target: &Path,
        marker: &str,
        stamp: Option<&str>,
    ) -> Result<(), String> {
        unpack_into(archive, target, marker, stamp, |archive, staging| {
            self.0.unpack(archive, staging)
        })
    }

    fn unpacked(&mut self, component: &Component, target: &Path) {
        self.0.unpacked(component, target);
    }
}

/// Downloads every component in turn into `root`, verifies it and unpacks archives (see
/// [`install::install_components`]).
pub(super) fn download(
    platform: &impl Platform,
    components: &[&Component],
    root: &Path,
    stop: &AtomicBool,
    report: impl FnMut(Part, u8),
    published: impl FnMut(&Component),
) -> Result<(), InstallError> {
    let request = InstallRequest {
        components,
        root,
        stop,
    };
    install::install_components(&request, &mut Installer(platform), report, published)
}

/// Whether an installed single-file component matches both its pinned size and its pinned SHA-256.
/// Never trusts the size alone.
pub(super) fn verify_component(root: &Path, component: &Component) -> bool {
    install::verify_component(root, component, sha256_file)
}

/// An engine ready to be used: its program, and the component to download first when it is not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnginePlan {
    pub exe: PathBuf,
    /// The program may use the graphics card; when false it is started for the processor only.
    pub gpu: bool,
    pub download: Option<&'static Component>,
}

impl EnginePlan {
    /// The plan of what the search found; `None` when there is no engine and none that can be
    /// downloaded (inside the Flatpak, or a release that is not published yet).
    pub fn of(resolution: Resolution, models: &Path) -> Option<EnginePlan> {
        match resolution {
            Resolution::Found(engine) => Some(EnginePlan {
                exe: engine.exe,
                gpu: engine.gpu,
                download: None,
            }),
            Resolution::Download(component) if component.is_pinned() => Some(EnginePlan {
                exe: component.main_file(models),
                gpu: true,
                download: Some(component),
            }),
            Resolution::Download(_) | Resolution::Unavailable => None,
        }
    }
}

#[cfg(test)]
pub(super) mod fake;
#[cfg(test)]
mod tests;
