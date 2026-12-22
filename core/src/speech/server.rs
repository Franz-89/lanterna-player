//! Starting a local server (`whisper-server`, `llama-server`) of a run: on a port nobody else holds,
//! until its model is loaded.

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use super::generation::{StartFailure, await_ready};
use super::platform::Platform;
use super::process::{
    PORT_ATTEMPTS, PortStartError, ServerLaunch, confirm_port_is_ours, start_with_fresh_port,
};
use super::run::Handle;
use super::whisper::wait_ready;

/// How long a server that answered its health check must stay alive and hold its port to be taken
/// for ours.
const PORT_SETTLE: Duration = Duration::from_millis(300);
/// How long one health check may take: a cancellation is seen after it at the latest.
const HEALTH_TIMEOUT: Duration = Duration::from_millis(500);

/// Which server to start and how.
pub(super) struct ServerStart<'a> {
    /// The name for the log, and of its log file in `data`.
    pub name: &'static str,
    pub exe: &'a Path,
    pub envs: &'a [(OsString, Option<OsString>)],
    pub data: &'a Path,
    /// How long it may take to load its model.
    pub timeout: Duration,
}

/// Starts the server and waits until its model is loaded; the process stays in the slot of `handle`.
/// `args(port)` are its arguments. Gives its port; the error says whether the program quit before it
/// was ready.
pub(super) fn start<P: Platform>(
    platform: &P,
    handle: &Handle<P::Server>,
    server: &ServerStart,
    args: impl Fn(u16) -> Vec<OsString>,
) -> Result<u16, (StartFailure, bool)> {
    let _ = std::fs::create_dir_all(server.data);
    let log = server.data.join(format!("{}.log", server.name));
    let exited = || handle.slot.exited();
    // The port is chosen before the server binds it: when someone else wins the race, another one is
    // tried.
    start_with_fresh_port(PORT_ATTEMPTS, |port| {
        // Also between two ports: a cancellation empties the slot, which looks like a lost port.
        if handle.stopped() {
            return Err(PortStartError::Failed((StartFailure::Cancelled, false)));
        }
        let args = args(port);
        let launch = ServerLaunch {
            exe: server.exe,
            args: &args,
            envs: server.envs,
            log: Some(&log),
        };
        let child = platform.start_server(&launch).map_err(|e| {
            log::warn!("speech: cannot start {}: {e}", server.exe.display());
            PortStartError::Failed((StartFailure::Failed, false))
        })?;
        handle.slot.set(child);
        let began = Instant::now();
        await_ready(
            server.name,
            &handle.stop,
            server.timeout,
            || wait_ready(port, HEALTH_TIMEOUT).is_ok(),
            exited,
        )
        .map_err(PortStartError::Failed)?;
        // Whatever answered the health check must be the child we started.
        if !confirm_port_is_ours(port, exited, PORT_SETTLE) {
            log::warn!(
                "speech: port {port} is not held by {}, trying another",
                server.name
            );
            handle.slot.kill();
            return Err(PortStartError::PortTaken);
        }
        log::info!(
            "speech: {} ready in {:.1} s",
            server.name,
            began.elapsed().as_secs_f64()
        );
        Ok(port)
    })
    .map_err(|e| match e {
        PortStartError::Failed(failure) => failure,
        PortStartError::PortTaken | PortStartError::NoPort => (StartFailure::Failed, false),
    })
}
