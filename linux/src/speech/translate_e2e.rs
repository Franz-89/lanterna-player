//! The local translation engine for real: `llama-server` with a model. Ignored by default; run with
//! `cargo test translate_e2e -- --ignored --nocapture` and
//!
//! - `LANTERNA_LLAMA_SERVER`: the `llama-server` program (it is started with `--version`);
//! - `LANTERNA_LLAMA_MODEL` (optional): a small GGUF model; with it the program is started with
//!   the arguments of the translation and must become ready and answer a short request.
//!
//! The runs themselves are tested in the core, over fake servers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lanterna_core::speech::platform::Platform;
use lanterna_core::speech::process::{ServerLaunch, llama_args_with_key};

use super::Events;
use super::platform::{Handle, LinuxPlatform};
use lanterna_core::speech::model_policy::Placement;

#[test]
#[ignore = "needs LANTERNA_LLAMA_SERVER (and LANTERNA_LLAMA_MODEL for the full check): see the module documentation"]
fn the_local_engine_starts_and_answers() {
    use lanterna_core::speech::whisper::wait_ready;
    use lanterna_core::speech::{ChatClient, LocalHttp};

    let Some(exe) = std::env::var_os("LANTERNA_LLAMA_SERVER").map(PathBuf::from) else {
        println!("skipped: LANTERNA_LLAMA_SERVER is not set");
        return;
    };
    let version = std::process::Command::new(&exe)
        .arg("--version")
        .output()
        .expect("the program runs");
    assert!(version.status.success(), "{version:?}");
    let Some(model) = std::env::var_os("LANTERNA_LLAMA_MODEL").map(PathBuf::from) else {
        println!(
            "llama-server runs ({} bytes of version text); no model: not started",
            version.stderr.len() + version.stdout.len()
        );
        return;
    };
    let port = lanterna_core::speech::process::free_port().unwrap();
    let key = lanterna_core::speech::process::generate_api_key();
    let slot = Handle::new().slot;
    let args = llama_args_with_key(&model, port, Placement::Gpu, 4, Some(&key));
    let launch = ServerLaunch {
        exe: &exe,
        args: &args,
        envs: &[],
        log: None,
    };
    let began = Instant::now();
    let platform = LinuxPlatform::new(Events::new());
    slot.set(platform.start_server(&launch).unwrap());
    let ready = loop {
        match wait_ready(port, Duration::from_millis(500)) {
            Ok(()) => break true,
            Err(_) if slot.exited() || began.elapsed() > Duration::from_secs(240) => break false,
            Err(_) => {}
        }
    };
    assert!(ready, "llama-server did not become ready");
    println!("llama-server ready in {:.1?}", began.elapsed());
    let mut client = ChatClient::new(
        Arc::new(LocalHttp),
        &format!("http://127.0.0.1:{port}"),
        "gemma",
        "subtitle lines",
    )
    .with_api_key(&key);
    client.timeout = Duration::from_secs(120);
    let answer = client
        .complete("Reply with the single word: OK", 8)
        .unwrap();
    assert!(!answer.trim().is_empty());
    slot.kill();
}
