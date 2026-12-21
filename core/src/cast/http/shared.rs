//! Leases for the one Windows LAN listener. Either feature can start it and the last one closes it.

use super::{remote::Session, *};

/// Longest a new cast waits for the old one to release the listener: the stop (3 s) and the session shutdown.
const LEASE_WAIT: Duration = Duration::from_secs(6);

#[derive(Default)]
pub(super) struct Routes {
    pub shared: bool,
    pub cast: Option<(Ipv4Addr, Ipv4Addr)>,
    pub remote: Option<Arc<Session>>,
}

/// A lazily opened IPv4 listener for phone remote control and DLNA.
/// The socket accepts only the TV or peers on the selected remote subnet.
#[derive(Default)]
pub struct LanHttp {
    server: Mutex<Option<Arc<CastServer>>>,
}

impl LanHttp {
    fn open(slot: &mut Option<Arc<CastServer>>) -> Result<&Arc<CastServer>> {
        if slot.is_none() {
            *slot = Some(Arc::new(CastServer::bind(
                ServerConfig {
                    bind_ip: Ipv4Addr::UNSPECIFIED.into(),
                    allowed_peers: Vec::new(),
                },
                true,
            )?));
        }
        Ok(slot.as_ref().unwrap())
    }

    /// Takes the TV route. The previous cast keeps it until its TV has answered the stop (up to 3 s) and its
    /// session is shut down, so a cast started right after "stop casting" waits for it (at most
    /// [`LEASE_WAIT`]) without holding any lock. Blocks: call it from a worker thread. Gives up at once
    /// when `cancel` is set.
    pub(crate) fn attach_cast(
        self: &Arc<Self>,
        local: Ipv4Addr,
        tv: Ipv4Addr,
        cancel: Option<&AtomicBool>,
    ) -> Result<CastLease> {
        let deadline = Instant::now() + LEASE_WAIT;
        loop {
            {
                let mut slot = lock(&self.server);
                let server = Self::open(&mut slot)?;
                let mut routes = lock(&server.inner.routes);
                if routes.cast.is_none() {
                    routes.cast = Some((local, tv));
                    return Ok(CastLease {
                        service: Arc::clone(self),
                        server: Arc::clone(server),
                    });
                }
            }
            if Instant::now() >= deadline || cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
                return Err(CoreError::Io("LAN listener already has a TV".into()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn attach_remote(&self, remote: Arc<Session>) -> Result<u16> {
        let mut slot = lock(&self.server);
        let server = Self::open(&mut slot)?;
        let mut routes = lock(&server.inner.routes);
        if routes.remote.is_some() {
            return Err(CoreError::Io(
                "LAN listener already has a phone remote".into(),
            ));
        }
        routes.remote = Some(remote);
        Ok(server.port())
    }

    pub(super) fn detach_remote(&self, remote: &Session) {
        let mut slot = lock(&self.server);
        let Some(server) = slot.as_ref() else { return };
        let idle = {
            let mut routes = lock(&server.inner.routes);
            routes.remote = None;
            routes.cast.is_none()
        };
        remote.close();
        server.cancel_connections(&remote.cancel);
        if idle {
            slot.take().unwrap().stop();
        }
    }
}

pub(crate) struct CastLease {
    service: Arc<LanHttp>,
    pub server: Arc<CastServer>,
}

impl Drop for CastLease {
    fn drop(&mut self) {
        let mut slot = lock(&self.service.server);
        self.server.clear();
        let idle = {
            let mut routes = lock(&self.server.inner.routes);
            routes.cast = None;
            routes.remote.is_none()
        };
        if idle {
            slot.take().unwrap().stop();
        }
    }
}
