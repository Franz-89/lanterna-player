//! The server: the shared state, the public `CastServer` and the accept loop.

use super::*;

#[derive(Clone)]
pub(super) enum MediaKind {
    File(PathBuf),
    Live {
        source: Arc<dyn LiveSource>,
        est_len: u64,
        duration: f64,
        features: &'static str,
    },
}

#[derive(Clone)]
pub(super) struct Media {
    pub(super) rel: String,
    pub(super) mime: String,
    pub(super) kind: MediaKind,
    pub(super) caption: Option<Url>,
    pub(super) cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
pub(super) struct Blob {
    pub(super) rel: String,
    pub(super) mime: String,
    pub(super) bytes: Arc<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) media: Option<Media>,
    pub(super) sub: Option<Blob>,
    pub(super) cover: Option<Blob>,
    pub(super) hint: Option<(f64, Instant)>,
}

type ConnEntry = (TcpStream, Option<Arc<AtomicBool>>);

pub(super) struct Inner {
    pub(super) token: String,
    base: String,
    addr: SocketAddr,
    allowed: Vec<IpAddr>,
    pub(super) routes: Mutex<shared::Routes>,
    stopping: AtomicBool,
    /// Connections from the TV (or any non-remote peer), capped by `MAX_CONNECTIONS`.
    active: AtomicUsize,
    /// Connections from phone-remote peers, capped by `MAX_REMOTE_CONNECTIONS` so they never use TV slots.
    remote_active: AtomicUsize,
    next_id: AtomicU64,
    next_n: AtomicU64,
    /// Connections accepted from allowed peers (any request counts, valid or not).
    pub(super) requests: AtomicU64,
    pub(super) state: Mutex<State>,
    /// Open connections (for shutdown) with the cancel flag of the resource they stream.
    pub(super) conns: Mutex<HashMap<u64, ConnEntry>>,
    /// Connections that run a live producer (an `ffmpeg`), oldest first.
    live: Mutex<Vec<u64>>,
}

impl Inner {
    fn slots(&self, cast_peer: bool) -> (&AtomicUsize, usize) {
        if cast_peer {
            (&self.active, MAX_CONNECTIONS)
        } else {
            (&self.remote_active, MAX_REMOTE_CONNECTIONS)
        }
    }

    /// Takes a connection slot from the budget of the peer's kind.
    pub(super) fn admit(&self, cast_peer: bool) -> bool {
        let (counter, max) = self.slots(cast_peer);
        try_acquire(counter, max)
    }

    pub(super) fn release(&self, cast_peer: bool) {
        self.slots(cast_peer).0.fetch_sub(1, Ordering::SeqCst);
    }

    /// Marks the resource as gone and closes the connections that stream it.
    fn cancel(&self, flag: &Arc<AtomicBool>) {
        flag.store(true, Ordering::SeqCst);
        for (stream, f) in lock(&self.conns).values() {
            if f.as_ref().is_some_and(|f| Arc::ptr_eq(f, flag)) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    /// Registers connection `id` as running a live producer and, when more than `MAX_LIVE` run, closes
    /// the oldest: a seek opens a new connection before the old one is closed, and many encodes at
    /// once can exceed the session limit of a GPU encoder or overload a weak CPU. Two may overlap
    /// (some renderers probe with a second GET while the first still plays). The returned guard
    /// unregisters it.
    pub(super) fn begin_live(self: &Arc<Self>, id: u64) -> LiveGuard {
        let older = {
            let mut live = lock(&self.live);
            live.push(id);
            let excess = live.len().saturating_sub(MAX_LIVE);
            live.drain(..excess).collect::<Vec<u64>>()
        };
        if !older.is_empty() {
            let conns = lock(&self.conns);
            for old in older {
                if let Some((stream, _)) = conns.get(&old) {
                    log::debug!("cast http: closing live connection {old}, replaced by {id}");
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
        }
        LiveGuard {
            inner: Arc::clone(self),
            id,
        }
    }

    fn url(&self, rel: &str) -> Url {
        let routes = lock(&self.routes);
        match routes.cast {
            Some((local, _)) => format!("http://{local}:{}/{rel}", self.addr.port()),
            None => format!("{}/{rel}", self.base),
        }
    }

    fn rel(&self, kind: &str, ext: &str) -> String {
        let n = self.next_n.fetch_add(1, Ordering::SeqCst) + 1;
        format!("{}/{kind}/{n}.{ext}", self.token)
    }
}

/// Live producers (encoders) that may run at once for the media.
const MAX_LIVE: usize = 2;

/// Keeps a connection in the list of live producers until dropped.
pub(super) struct LiveGuard {
    inner: Arc<Inner>,
    id: u64,
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        lock(&self.inner.live).retain(|&i| i != self.id);
    }
}

/// The running server. Dropping it stops it.
pub struct CastServer {
    pub(super) inner: Arc<Inner>,
    listener: Mutex<Option<JoinHandle<()>>>,
}

impl CastServer {
    /// Binds `bind_ip:0` and starts accepting.
    pub fn start(config: ServerConfig) -> Result<CastServer> {
        Self::bind(config, false)
    }

    pub(super) fn bind(config: ServerConfig, shared: bool) -> Result<CastServer> {
        let listener = TcpListener::bind((config.bind_ip, 0))?;
        let addr = listener.local_addr()?;
        let host = match addr.ip() {
            IpAddr::V6(v6) => format!("[{v6}]"),
            v4 => v4.to_string(),
        };
        let inner = Arc::new(Inner {
            token: random_token(),
            base: format!("http://{host}:{}", addr.port()),
            addr,
            allowed: config.allowed_peers,
            routes: Mutex::new(shared::Routes {
                shared,
                ..Default::default()
            }),
            stopping: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            remote_active: AtomicUsize::new(0),
            next_id: AtomicU64::new(0),
            next_n: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            state: Mutex::new(State::default()),
            conns: Mutex::new(HashMap::new()),
            live: Mutex::new(Vec::new()),
        });
        let inner2 = inner.clone();
        let handle = thread::Builder::new()
            .name("cast-http-accept".into())
            .spawn(move || accept_loop(listener, inner2))
            .map_err(|e| CoreError::Io(e.to_string()))?;
        log::info!("cast http server listening on {}", inner.base);
        Ok(CastServer {
            inner,
            listener: Mutex::new(Some(handle)),
        })
    }

    /// Base URL (`http://ip:port`).
    pub fn base_url(&self) -> &str {
        &self.inner.base
    }

    pub(super) fn port(&self) -> u16 {
        self.inner.addr.port()
    }

    pub(super) fn cancel_connections(&self, flag: &Arc<AtomicBool>) {
        self.inner.cancel(flag);
    }

    /// How many connections the allowed peers have opened since the server started. It only grows,
    /// so a caller can tell whether the TV has asked for anything since a given moment.
    pub fn requests_served(&self) -> u64 {
        self.inner.requests.load(Ordering::SeqCst)
    }

    /// Serves a file with byte ranges, replacing the current media (and its subtitle).
    pub fn set_file(
        &self,
        path: impl AsRef<Path>,
        mime: &str,
        subtitle: Option<SidecarSub>,
    ) -> Url {
        let path = path.as_ref().to_path_buf();
        let rel = self.inner.rel("media", &safe_ext(&path, "bin"));
        self.install_media(rel, mime, MediaKind::File(path), subtitle)
    }

    /// Serves a live stream with an estimated length (see module docs), replacing the current media.
    pub fn set_live(
        &self,
        source: Box<dyn LiveSource>,
        mime: &str,
        est_len: u64,
        duration: f64,
        subtitle: Option<SidecarSub>,
    ) -> Url {
        self.set_live_with(source, mime, FEATURES_LIVE, est_len, duration, subtitle)
    }

    /// Like [`CastServer::set_live`] with the `contentFeatures.dlna.org` value of the stream (for instance
    /// an audio stream, which has no MPEG-TS profile name).
    pub(crate) fn set_live_with(
        &self,
        source: Box<dyn LiveSource>,
        mime: &str,
        features: &'static str,
        est_len: u64,
        duration: f64,
        subtitle: Option<SidecarSub>,
    ) -> Url {
        let ext = if features == FEATURES_LIVE_AUDIO {
            "aac"
        } else {
            "ts"
        };
        let rel = self.inner.rel("stream", ext);
        let kind = MediaKind::Live {
            source: Arc::from(source),
            est_len,
            duration,
            features,
        };
        self.install_media(rel, mime, kind, subtitle)
    }

    /// Serves the cover (album art), replacing the previous one.
    pub fn set_cover(&self, bytes: Vec<u8>, mime: &str) -> Url {
        let ext = if mime.contains("png") { "png" } else { "jpg" };
        let rel = self.inner.rel("cover", ext);
        let blob = Blob {
            rel: rel.clone(),
            mime: mime.to_string(),
            bytes: Arc::new(bytes),
        };
        lock(&self.inner.state).cover = Some(blob);
        self.inner.url(&rel)
    }

    /// URL of the current sidecar subtitle, if any.
    pub fn subtitle_url(&self) -> Option<Url> {
        lock(&self.inner.state)
            .sub
            .as_ref()
            .map(|s| self.inner.url(&s.rel))
    }

    /// Tells the server that Lanterna itself just asked the TV to seek to `t` seconds, so the next
    /// live request (within [`HINT_WINDOW`]) starts there instead of at the byte-proportional time.
    pub fn seek_hint(&self, t: f64) {
        lock(&self.inner.state).hint = Some((t, Instant::now()));
    }

    /// Removes every resource; requests for them get 404 and running streams are closed.
    pub fn clear(&self) {
        let old = {
            let mut st = lock(&self.inner.state);
            st.sub = None;
            st.cover = None;
            st.hint = None;
            st.media.take()
        };
        if let Some(m) = old {
            self.inner.cancel(&m.cancel);
        }
    }

    /// Stops the listener, closes the active streams and waits for the listener thread.
    pub fn stop(&self) {
        if self.inner.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        self.clear();
        // Wake the accept loop.
        let wake = if self.inner.addr.ip().is_unspecified() {
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), self.inner.addr.port())
        } else {
            self.inner.addr
        };
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(1));
        if let Some(h) = lock(&self.listener).take() {
            let _ = h.join();
        }
        for (stream, _) in lock(&self.inner.conns).values() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        log::info!("cast http server stopped");
    }

    fn install_media(
        &self,
        rel: String,
        mime: &str,
        kind: MediaKind,
        subtitle: Option<SidecarSub>,
    ) -> Url {
        let inner = &self.inner;
        let sub = subtitle.map(|s| Blob {
            rel: inner.rel("sub", "srt"),
            mime: "text/srt;charset=utf-8".into(),
            bytes: Arc::new(s.srt),
        });
        let media = Media {
            rel: rel.clone(),
            mime: mime.to_string(),
            kind,
            caption: sub.as_ref().map(|s| inner.url(&s.rel)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let old = {
            let mut st = lock(&inner.state);
            st.sub = sub;
            st.hint = None;
            st.media.replace(media)
        };
        if let Some(m) = old {
            inner.cancel(&m.cancel);
        }
        inner.url(&rel)
    }
}

impl Drop for CastServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Refusals in flight; above [`MAX_REFUSERS`] a refused connection is just dropped.
static REFUSERS: AtomicUsize = AtomicUsize::new(0);
const MAX_REFUSERS: usize = 8;

/// Takes a refuser slot when fewer than `max` are in use.
pub(super) fn try_acquire(counter: &AtomicUsize, max: usize) -> bool {
    if counter.fetch_add(1, Ordering::SeqCst) >= max {
        counter.fetch_sub(1, Ordering::SeqCst);
        return false;
    }
    true
}

/// Gives the slot back when the refuser thread ends (or never starts).
struct RefuserSlot;

impl Drop for RefuserSlot {
    fn drop(&mut self) {
        REFUSERS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Refuses on a short-lived thread, so a slow or hostile client never holds the accept loop. At most
/// [`MAX_REFUSERS`] run at once; beyond that the connection is closed without an answer.
fn refuse_in_background(stream: TcpStream, status: u16) {
    if !try_acquire(&REFUSERS, MAX_REFUSERS) {
        return;
    }
    let slot = RefuserSlot;
    let _ = thread::Builder::new()
        .name("cast-http-refuse".into())
        .spawn(move || {
            let _slot = slot;
            refuse(stream, status);
        });
}

fn accept_loop(listener: TcpListener, inner: Arc<Inner>) {
    for conn in listener.incoming() {
        if inner.stopping.load(Ordering::SeqCst) {
            break;
        }
        let stream = match conn {
            Ok(s) => s,
            Err(e) => {
                log::debug!("cast http accept failed: {e}");
                thread::sleep(ACCEPT_ERROR_PAUSE);
                continue;
            }
        };
        let Ok(peer) = stream.peer_addr() else {
            continue;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let (cast_peer, remote) = {
            let routes = lock(&inner.routes);
            let cast_peer = if routes.shared {
                routes.cast.is_some_and(|(local, tv)| {
                    peer.ip() == IpAddr::V4(tv)
                        && stream
                            .local_addr()
                            .is_ok_and(|addr| addr.ip() == IpAddr::V4(local))
                })
            } else {
                peer_allowed(&inner.allowed, peer.ip())
            };
            let remote = routes.remote.as_ref().filter(|remote| {
                stream
                    .local_addr()
                    .is_ok_and(|local| remote.allows(local.ip(), peer.ip()))
            });
            (cast_peer, remote.cloned())
        };
        if !cast_peer && remote.is_none() {
            log::warn!("cast http: refused connection from {} (403)", peer.ip());
            refuse_in_background(stream, 403);
            continue;
        }
        if !inner.admit(cast_peer) {
            log::warn!("cast http: too many connections, {} gets 503", peer.ip());
            refuse_in_background(stream, 503);
            continue;
        }
        let id = inner.next_id.fetch_add(1, Ordering::SeqCst);
        if let Ok(clone) = stream.try_clone() {
            // A remote-only peer is tagged before its request is read, so turning the remote off
            // also closes sockets that are still sending headers.
            let tag = remote
                .as_ref()
                .filter(|_| !cast_peer)
                .map(|remote| Arc::clone(&remote.cancel));
            lock(&inner.conns).insert(id, (clone, tag));
        }
        let inner2 = inner.clone();
        let spawned = thread::Builder::new()
            .name("cast-http-conn".into())
            .spawn(move || {
                handle_connection(
                    &inner2,
                    Connection {
                        id,
                        peer,
                        cast_peer,
                        remote,
                    },
                    stream,
                );
                lock(&inner2.conns).remove(&id);
                inner2.release(cast_peer);
            });
        if spawned.is_err() {
            lock(&inner.conns).remove(&id);
            inner.release(cast_peer);
        }
    }
}

pub(super) struct Connection {
    pub id: u64,
    pub peer: SocketAddr,
    pub cast_peer: bool,
    pub remote: Option<Arc<remote::Session>>,
}
