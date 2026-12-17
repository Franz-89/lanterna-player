#![windows_subsystem = "windows"]

use std::io;
use std::process::ExitCode;

use lanterna_setup::{Engine, cli};

const PAYLOAD: &[u8] = include_bytes!(env!("LANTERNA_EMBEDDED_PAYLOAD"));

fn main() -> ExitCode {
    cli::run(|args| {
        if !args.silent {
            log::info!("The graphical installer is pending. Running in silent mode.");
        }
        if cfg!(lanterna_fixture) {
            return Err(io::Error::other("This build contains the test payload. Build with LANTERNA_PAYLOAD to install Lanterna."));
        }
        Engine::for_environment(args.test_root.as_deref(), args.dir)?.install_silent(PAYLOAD, args.language.as_deref())?;
        Ok(())
    })
}
