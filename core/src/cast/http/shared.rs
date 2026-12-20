//! Leases for the one Windows LAN listener. Either feature can start it and the last one closes it.

use super::{remote::Session, *};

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

    pub(crate) fn attach_cast(
        self: &Arc<Self>,
        local: Ipv4Addr,
        tv: Ipv4Addr,
    ) -> Result<CastLease> {
        let mut slot = lock(&self.server);
        let server = Self::open(&mut slot)?;
        let mut routes = lock(&server.inner.routes);
        if routes.cast.is_some() {
            return Err(CoreError::Io("LAN listener already has a TV".into()));
        }
        routes.cast = Some((local, tv));
        Ok(CastLease {
            service: Arc::clone(self),
            server: Arc::clone(server),
        })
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
