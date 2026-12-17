#![windows_subsystem = "windows"]

use std::process::ExitCode;

use lanterna_setup::{Engine, UninstallOptions, cli};

fn main() -> ExitCode {
    cli::run(|args| {
        let forwarded = args.forwarded()?;
        let engine = Engine::for_environment(args.test_root.as_deref(), args.dir)?;
        engine.uninstall_running(UninstallOptions::default(), forwarded, args.wait_handle)
    })
}
