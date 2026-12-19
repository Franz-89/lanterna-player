//! Where the translation runs: a local server or an online service, and the plan for a local one.

use super::*;

/// How the translation reaches its model.
pub(super) enum Backend {
    /// `llama-server` on this computer, started when needed, with the model and the place the
    /// choice from the hardware gave.
    Local {
        exe: PathBuf,
        plan: Plan,
        port: Option<u16>,
        /// The key this server was started with; a restarted server has a new one.
        key: Option<String>,
    },
    /// A chat server that is already running (tests only).
    #[cfg(test)]
    Fixed(ChatClient),
}

impl Backend {
    /// A client of the running server, starting one when there is none (or it died).
    pub(crate) fn ensure_client(&mut self, cfg: &Config) -> Result<ChatClient, TOutcome> {
        self.ensure_client_started(cfg).map(|(client, _)| client)
    }

    /// Like [`Self::ensure_client`], saying whether a server was started now.
    pub(crate) fn ensure_client_started(
        &mut self,
        cfg: &Config,
    ) -> Result<(ChatClient, bool), TOutcome> {
        match self {
            #[cfg(test)]
            Backend::Fixed(client) => Ok((client.clone(), false)),
            Backend::Local {
                exe,
                plan,
                port,
                key,
            } => {
                let (p, started) = match (*port, key.as_ref()) {
                    (Some(p), Some(_)) if !cfg.slot.exited() => (p, false),
                    _ => {
                        let (p, k) = start_llama(cfg, exe, *plan)?;
                        *port = Some(p);
                        *key = Some(k);
                        (p, true)
                    }
                };
                let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
                let mut client =
                    ChatClient::new(transport, &format!("http://127.0.0.1:{p}"), plan.model.id())
                        .with_api_key(key.as_deref().unwrap_or_default());
                client.timeout = Duration::from_secs(180);
                Ok((client, started))
            }
        }
    }

    /// The server was stopped: the next request starts a new one.
    pub(crate) fn forget_server(&mut self) {
        // In tests there is a second kind of backend, so the pattern can fail.
        #[allow(irrefutable_let_patterns)]
        if let Backend::Local { port, key, .. } = self {
            *port = None;
            *key = None;
        }
    }
}

/// What the local engine needs before it can start.
pub enum LocalPlan {
    /// This computer cannot translate locally in this version (no engine can be had).
    Unavailable,
    Ready {
        exe: PathBuf,
        download: Option<&'static Component>,
    },
}

/// Where the engine comes from: the search of [`runtime::resolve_runtime_here`], and "unavailable" when
/// there is no engine and none that can be downloaded (the Flatpak, or a release not published yet).
pub fn local_plan(resolution: Resolution, models: &Path) -> LocalPlan {
    match resolution {
        Resolution::Found(engine) => LocalPlan::Ready {
            exe: engine.exe,
            download: None,
        },
        Resolution::Download(component) if component.is_pinned() => LocalPlan::Ready {
            exe: component.main_file(models),
            download: Some(component),
        },
        Resolution::Download(_) | Resolution::Unavailable => LocalPlan::Unavailable,
    }
}
