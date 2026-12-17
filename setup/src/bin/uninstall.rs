#![windows_subsystem = "windows"]

use std::process::ExitCode;

use lanterna_setup::{Engine, UninstallOptions, cli};

fn main() -> ExitCode {
    cli::run(|args| {
        let engine = Engine::for_environment(args.test_root.as_deref(), args.dir)?;
        engine.uninstall_running(UninstallOptions::default(), std::env::args_os().skip(1), args.wait_handle)
    })
}
