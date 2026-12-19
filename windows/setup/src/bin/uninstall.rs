#![windows_subsystem = "windows"]

use std::process::ExitCode;

use lanterna_setup::{Engine, UninstallOptions, cli, ui};

fn main() -> ExitCode {
    cli::run_interactive(true, |args| {
        if !args.silent {
            return ui::uninstall(&args);
        }
        let forwarded = args.forwarded()?;
        let engine =
            Engine::for_environment(args.test_root.as_deref(), args.dir)?.without_firewall_prompt();
        engine.uninstall_running(UninstallOptions::default(), forwarded, args.wait_handle)
    })
}
