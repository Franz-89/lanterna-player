use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::process::ExitCode;

use lanterna_setup::payload;

fn pack(args: &[OsString]) -> io::Result<()> {
    let [out, path, version_flag, version, root] = args else {
        return Err(usage());
    };
    if out != OsStr::new("--out") || version_flag != OsStr::new("--version") {
        return Err(usage());
    }
    let manifest = payload::pack(
        Path::new(root),
        Path::new(path),
        version.to_str().ok_or_else(usage)?,
    )?;
    println!(
        "Packed {} files for Lanterna {} ({} bytes)",
        manifest.files.len(),
        manifest.version,
        std::fs::metadata(path)?.len()
    );
    Ok(())
}

fn usage() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Usage: lanterna-pack --out <file> --version <x.y.z> <dir>",
    )
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Err(error) = pack(&args) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
