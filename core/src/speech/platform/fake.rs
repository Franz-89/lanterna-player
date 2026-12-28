//! An application made of closures, for the tests of the two workers: its servers are threads of the
//! test that answer over the loopback, its downloads write small files, and every event can stop the
//! run or panic.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use super::*;
use crate::common::test_folder::TestFolder;
use crate::speech::model_policy::{CpuInfo, GIB, Gpu, GpuInfo, Hardware};
use crate::speech::run::{Dirs, Handle, TranslateEvent};
use crate::speech::runtime::Engine;

/// What a fake server does with a request.
pub enum Reply {
    /// Answers with this status and JSON body.
    Json(u16, String),
    /// Dies, as a server whose driver fails on the first real work.
    Crash,
    /// Never answers: the request ends when the server is killed.
    Hang,
}

/// How a server that is started behaves.
pub enum Behaviour {
    /// The program cannot be started at all.
    CannotStart,
    /// It quits before it is ready.
    Quits,
    /// It never finishes loading its model.
    Loads,
    /// It loads and answers the requests.
    Serves,
}

/// One start of a server: what it was asked.
#[derive(Debug, Clone)]
pub struct Launch {
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// The device the graphics engine may see (`None`: cleared).
    pub device: Option<String>,
}

impl Launch {
    pub fn has(&self, arg: &str) -> bool {
        self.args.iter().any(|a| a == arg)
    }

    /// The value after `name`.
    pub fn value(&self, name: &str) -> Option<&str> {
        let at = self.args.iter().position(|a| a == name)?;
        self.args.get(at + 1).map(String::as_str)
    }
}

/// A server that lives in threads of the test.
pub struct FakeServer {
    alive: Arc<AtomicBool>,
}

impl ManagedChild for FakeServer {
    const WAITS_FOR_EXIT: bool = false;

    fn exited(&mut self) -> bool {
        !self.alive.load(Ordering::SeqCst)
    }

    fn kill(self) {}
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

type OnFetch = Box<dyn Fn(&Component) -> Result<(), FetchError> + Send + Sync>;
type OnRequest = Box<dyn FnMut(&str) -> Reply + Send>;

pub struct Fake {
    pub dir: TestFolder,
    pub events: Mutex<Vec<SpeechEvent>>,
    pub questions: Mutex<Vec<Ask>>,
    pub launches: Mutex<Vec<Launch>>,
    pub fetched: Mutex<Vec<&'static str>>,
    /// The answer to every question; `None` leaves the user thinking until the run is stopped.
    pub answer: Option<bool>,
    pub engine: Resolution,
    pub hardware: Arc<Hardware>,
    /// How many readings go by before the graphics card can be listed.
    pub unlisted: AtomicUsize,
    pub ram: u64,
    /// How the nth start (from 0) of a server goes.
    pub server: Box<dyn Fn(usize) -> Behaviour + Send + Sync>,
    pub on_request: Arc<Mutex<OnRequest>>,
    pub fetch_result: OnFetch,
    pub unpack_result: Result<(), String>,
    /// Runs on the worker's thread before each event is recorded.
    pub on_event: Box<dyn Fn(&SpeechEvent) + Send + Sync>,
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A card of `kind` with `vram_gib` GiB, and a processor that meets every requirement.
pub fn hardware(kind: Gpu, vram_gib: u64) -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: GpuInfo {
            kind,
            name: "Test card".into(),
            vram: vram_gib * GIB,
            index: 2,
        },
        cpu: CpuInfo {
            name: "Test CPU".into(),
            logical: 8,
            avx2: true,
            ram_total: 16 * GIB,
        },
    })
}

impl Fake {
    /// A computer with a good card and an engine, a user who says yes, downloads that work and
    /// servers that answer every request with `reply`.
    pub fn new(reply: impl FnMut(&str) -> Reply + Send + 'static) -> Fake {
        let dir = TestFolder::new();
        std::fs::write(dir.path().join("film.mkv"), b"x").unwrap();
        std::fs::write(dir.path().join("ffmpeg"), b"x").unwrap();
        let exe = dir.path().join("engine/server");
        Fake {
            dir,
            events: Mutex::default(),
            questions: Mutex::default(),
            launches: Mutex::default(),
            fetched: Mutex::default(),
            answer: Some(true),
            engine: Resolution::Found(Engine { exe, gpu: true }),
            hardware: hardware(Gpu::Discrete, 12),
            unlisted: AtomicUsize::new(0),
            ram: 8 * GIB,
            server: Box::new(|_| Behaviour::Serves),
            on_request: Arc::new(Mutex::new(Box::new(reply))),
            fetch_result: Box::new(|_| Ok(())),
            unpack_result: Ok(()),
            on_event: Box::new(|_| {}),
        }
    }

    pub fn dirs(&self) -> Dirs {
        Dirs {
            models: self.dir.path().join("models"),
            subtitles: self.dir.path().join("subtitles"),
            data: self.dir.path().join("data"),
        }
    }

    pub fn film(&self) -> PathBuf {
        self.dir.path().join("film.mkv")
    }

    /// Stops the run of `handle` as soon as an event matches.
    pub fn stop_at(
        &mut self,
        handle: &Handle<FakeServer>,
        matches: impl Fn(&SpeechEvent) -> bool + Send + Sync + 'static,
    ) {
        let handle = handle.clone();
        self.on_event = Box::new(move |event| {
            if matches(event) {
                handle.cancel();
            }
        });
    }

    pub fn events(&self) -> Vec<SpeechEvent> {
        lock(&self.events).clone()
    }

    pub fn translate_events(&self) -> Vec<TranslateEvent> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                SpeechEvent::Translate(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    pub fn launches(&self) -> Vec<Launch> {
        lock(&self.launches).clone()
    }

    pub fn fetched(&self) -> Vec<&'static str> {
        lock(&self.fetched).clone()
    }

    pub fn questions(&self) -> Vec<Ask> {
        lock(&self.questions).clone()
    }
}

impl Platform for Fake {
    type Server = FakeServer;
    const TRANSLATION_POLICY: TranslationPolicy = TranslationPolicy::CpuFallback;

    fn send(&self, event: SpeechEvent) {
        (self.on_event)(&event);
        lock(&self.events).push(event);
    }

    fn text(&self, sentence: Sentence) -> String {
        format!("{sentence:?}")
    }

    fn ask(&self, ask: Ask, stop: &Arc<AtomicBool>) -> bool {
        lock(&self.questions).push(ask);
        while self.answer.is_none() && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.answer.unwrap_or(false)
    }

    fn start_server(&self, launch: &ServerLaunch) -> io::Result<FakeServer> {
        let launch = Launch {
            exe: launch.exe.to_path_buf(),
            args: launch
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            device: launch.envs[0]
                .1
                .as_ref()
                .map(|v| v.to_string_lossy().into_owned()),
        };
        let port: u16 = launch.value("--port").unwrap().parse().unwrap();
        let nth = {
            let mut launches = lock(&self.launches);
            launches.push(launch);
            launches.len() - 1
        };
        let loading = match (self.server)(nth) {
            Behaviour::CannotStart => return Err(io::ErrorKind::PermissionDenied.into()),
            Behaviour::Quits => {
                let alive = Arc::new(AtomicBool::new(false));
                return Ok(FakeServer { alive });
            }
            Behaviour::Loads => true,
            Behaviour::Serves => false,
        };
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let alive = Arc::new(AtomicBool::new(true));
        let (running, on_request) = (Arc::clone(&alive), Arc::clone(&self.on_request));
        std::thread::spawn(move || {
            while running.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, loading, &running, &on_request),
                    Err(_) => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        Ok(FakeServer { alive })
    }

    fn start_tool(&self, _: &mut Command) -> io::Result<Child> {
        unreachable!("the fake cuts the audio itself")
    }

    fn extract_chunk(&self, _: &ChunkRequest, stop: &AtomicBool) -> Result<Vec<u8>, ExtractError> {
        if stop.load(Ordering::SeqCst) {
            Err(ExtractError::Stopped)
        } else {
            Ok(b"wav".to_vec())
        }
    }

    fn engine(&self, _: RuntimeKind, _: &Path) -> Resolution {
        self.engine.clone()
    }

    fn hardware(&self) -> Reading {
        let left = |n: usize| n.checked_sub(1);
        let unlisted = self
            .unlisted
            .try_update(Ordering::SeqCst, Ordering::SeqCst, left)
            .is_ok();
        Reading {
            hardware: match unlisted {
                true => hardware(Gpu::None, 0),
                false => Arc::clone(&self.hardware),
            },
            definitive: !unlisted,
        }
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        Some(self.dir.path().join("ffmpeg"))
    }

    fn available_ram(&self) -> u64 {
        self.ram
    }

    fn fetch(
        &self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), FetchError> {
        lock(&self.fetched).push(component.id);
        if !progress(component.size / 2) {
            return Err(FetchError::Cancelled);
        }
        (self.fetch_result)(component)?;
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(dest, b"fetched").unwrap();
        progress(component.size);
        Ok(())
    }

    fn free_space(&self, _: &Path) -> Option<u64> {
        None
    }

    fn unpack(&self, archive: &Path, staging: &Path) -> Result<(), String> {
        self.unpack_result.clone()?;
        assert!(archive.is_file());
        for name in ["whisper-server", "llama-server"] {
            std::fs::write(staging.join(name), b"exe").unwrap();
            std::fs::write(staging.join(format!("{name}.exe")), b"exe").unwrap();
        }
        Ok(())
    }
}

/// Reads one request and answers it. `/health` says whether the model is loaded.
fn serve(
    mut stream: TcpStream,
    loading: bool,
    running: &AtomicBool,
    on_request: &Mutex<OnRequest>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut got = Vec::new();
    let mut buf = [0u8; 8192];
    let request = loop {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
            _ => return,
        }
        let text = String::from_utf8_lossy(&got).into_owned();
        let Some(end) = text.find("\r\n\r\n") else {
            continue;
        };
        let length = text[..end]
            .to_lowercase()
            .lines()
            .find_map(|l| l.strip_prefix("content-length:").map(str::to_string))
            .and_then(|l| l.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if got.len() >= end + 4 + length {
            break text;
        }
    };
    let reply = if request.starts_with("GET ") {
        Reply::Json(if loading { 503 } else { 200 }, "{}".into())
    } else {
        lock(on_request)(&request)
    };
    match reply {
        Reply::Json(status, body) => {
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
        }
        Reply::Crash => running.store(false, Ordering::SeqCst),
        Reply::Hang => {
            while running.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
