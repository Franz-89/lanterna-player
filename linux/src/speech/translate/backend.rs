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
    },
    /// A chat server that is already running (tests only).
    #[cfg(test)]
    Fixed(ChatClient),
}

impl Backend {
    /// A client of the running server, starting one when there is none (or it died).
    pub(crate) fn ensure_client(&mut self, cfg: &Config) -> Result<ChatClient, TOutcome> {
        match self {
            #[cfg(test)]
            Backend::Fixed(client) => Ok(client.clone()),
            Backend::Local { exe, plan, port } => {
                let p = match *port {
                    Some(p) if !cfg.slot.exited() => p,
                    _ => {
                        let p = start_llama(cfg, exe, *plan)?;
                        *port = Some(p);
                        p
                    }
                };
                let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
                let mut client =
                    ChatClient::new(transport, &format!("http://127.0.0.1:{p}"), plan.model.id());
                client.timeout = Duration::from_secs(180);
                Ok(client)
            }
        }
    }

    /// The server was stopped: the next request starts a new one.
    pub(crate) fn forget_server(&mut self) {
        // In tests there is a second kind of backend, so the pattern can fail.
        #[allow(irrefutable_let_patterns)]
        if let Backend::Local { port, .. } = self {
            *port = None;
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
