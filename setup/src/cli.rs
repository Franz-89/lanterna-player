//! Command line shared by setup and uninstall.
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub silent: bool,
    pub language: Option<String>,
    pub log: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    /// Hidden `--test-root <dir>`: run entirely inside a sandbox (see `Environment`).
    pub test_root: Option<PathBuf>,
    /// Hidden `--wait-handle=<n>`: the relocated uninstaller waits for this inherited process handle.
    pub wait_handle: Option<usize>,
}

impl Args {
    /// Arguments for the relocated uninstaller, with paths resolved against the current folder.
    pub fn forwarded(&self) -> io::Result<Vec<OsString>> {
        let mut args: Vec<OsString> = Vec::new();
        if let Some(root) = &self.test_root {
            args.push("--test-root".into());
            args.push(crate::normalize(root)?.into_os_string());
        }
        if self.silent {
            args.push("/VERYSILENT".into());
        }
        for (name, path) in [("/DIR=", &self.dir), ("/LOG=", &self.log)] {
            if let Some(path) = path {
                let mut arg = OsString::from(name);
                arg.push(crate::normalize(path)?);
                args.push(arg);
            }
        }
        Ok(args)
    }
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> io::Result<Args> {
    let mut options = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--test-root" {
            options.test_root = Some(required(args.next(), "--test-root")?.into());
            continue;
        }
        if let Some(value) = arg.to_str().and_then(|text| text.strip_prefix("--test-root=")) {
            options.test_root = Some(required(Some(value.into()), "--test-root")?.into());
            continue;
        }
        if let Some(value) = arg.to_str().and_then(|text| text.strip_prefix("--wait-handle=")) {
            options.wait_handle = Some(value.parse().map_err(|_|
                io::Error::new(io::ErrorKind::InvalidInput, "Invalid --wait-handle"))?);
            continue;
        }
        let units: Vec<_> = arg.encode_wide().collect();
        let equals = units.iter().position(|&unit| unit == u16::from(b'='));
        let name = String::from_utf16_lossy(&units[..equals.unwrap_or(units.len())]).to_ascii_uppercase();
        let value = equals.map(|index| OsString::from_wide(&units[index + 1..]));
        match name.as_str() {
            "/SILENT" | "/VERYSILENT" => options.silent = true,
            "/SUPPRESSMSGBOXES" | "/NORESTART" | "/SP-" => {}
            "/LANG" => options.language = Some(required(value, "/LANG")?.to_string_lossy().into_owned()),
            "/LOG" => options.log = value.filter(|text| !text.is_empty()).map(PathBuf::from),
            "/DIR" => options.dir = Some(required(value, "/DIR")?.into()),
            _ if name.starts_with('/') => {}
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput,
                format!("Unexpected argument: {}", arg.to_string_lossy()))),
        }
    }
    Ok(options)
}

fn required(value: Option<OsString>, name: &str) -> io::Result<OsString> {
    value.filter(|text| !text.is_empty()).ok_or_else(||
        io::Error::new(io::ErrorKind::InvalidInput, format!("Expected a value for {name}")))
}

struct FileLog(Mutex<File>);

impl log::Log for FileLog {
    fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
        meta.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) && let Ok(mut file) = self.0.lock() {
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            if let Err(error) = writeln!(file, "{} [{}] {}", time.as_secs(), record.level(), record.args()) {
                eprintln!("Cannot write the setup log: {error}");
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.0.lock() {
            let _ = file.flush();
        }
    }
}

/// Finds `--test-root` before full parsing, so a bad argument elsewhere cannot leave the sandbox.
fn scan_test_root(args: &[OsString]) -> Option<PathBuf> {
    let mut found = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--test-root" {
            found = iter.next().filter(|value| !value.is_empty()).map(PathBuf::from);
        } else if let Some(value) = arg.to_str().and_then(|text| text.strip_prefix("--test-root="))
            && !value.is_empty()
        {
            found = Some(PathBuf::from(value));
        }
    }
    found
}

fn log_path(path: Option<&OsStr>, test_root: Option<&std::path::Path>) -> PathBuf {
    let default = test_root.map_or_else(std::env::temp_dir, std::path::Path::to_path_buf)
        .join("Lanterna-Setup.log");
    let mut path = path.map(std::path::Path::new);
    if let (Some(root), Some(requested)) = (test_root, path)
        && !crate::is_inside(requested, root).unwrap_or(false)
    {
        eprintln!("Ignoring /LOG outside the test root: {}", requested.display());
        path = None;
    }
    path.map_or(default, std::path::Path::to_path_buf)
}

pub(crate) fn resolved_log_path(args: &Args) -> PathBuf {
    log_path(args.log.as_ref().map(|path| path.as_os_str()), args.test_root.as_deref())
}

fn open_log(path: Option<&OsStr>, test_root: Option<&std::path::Path>) -> io::Result<()> {
    if let Some(root) = test_root {
        std::fs::create_dir_all(root)?;
    }
    let path = log_path(path, test_root);
    let mut file = OpenOptions::new().create(true).append(true).open(&path)
        .map_err(|error| io::Error::new(error.kind(), format!("Cannot open log {}: {error}", path.display())))?;
    // The log is UTF-8 (Windows error texts carry accents). A BOM on a new file lets Windows
    // PowerShell 5.1 and Notepad read it as UTF-8 instead of the ANSI code page.
    if file.metadata().map(|meta| meta.len() == 0).unwrap_or(false) {
        let _ = file.write_all(b"\xEF\xBB\xBF");
    }
    log::set_boxed_logger(Box::new(FileLog(Mutex::new(file)))).map_err(io::Error::other)?;
    log::set_max_level(log::LevelFilter::Info);
    Ok(())
}

pub fn run(action: impl FnOnce(Args) -> io::Result<()>) -> ExitCode {
    run_impl(None, action)
}

pub fn run_interactive(uninstall: bool, action: impl FnOnce(Args) -> io::Result<()>) -> ExitCode {
    run_impl(Some(uninstall), action)
}

fn run_impl(uninstall: Option<bool>, action: impl FnOnce(Args) -> io::Result<()>) -> ExitCode {
    let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
    let test_root = scan_test_root(&raw);
    let silent = raw.iter().any(|arg| {
        let arg = arg.to_string_lossy();
        let name = arg.split('=').next().unwrap_or_default();
        name.eq_ignore_ascii_case("/SILENT") || name.eq_ignore_ascii_case("/VERYSILENT")
    });
    let args = parse(raw);
    let path = args.as_ref().ok().and_then(|args| args.log.as_deref()).map(std::path::Path::as_os_str);
    // Nothing is logged when the command line is invalid: the sandbox is then unknown.
    // A log that cannot be opened must never stop an installation.
    if args.is_ok()
        && let Err(error) = open_log(path, test_root.as_deref())
    {
        eprintln!("File logging is off: {error}");
    }
    let result = match (args, uninstall) {
        (Err(error), Some(uninstall)) if !silent => crate::ui::argument_error(uninstall, error),
        (parsed, _) => parsed.and_then(action),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error}");
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_root_is_found_before_parsing() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(scan_test_root(&args(&["/DIR=", "--test-root", r"C:\sb"])), Some(PathBuf::from(r"C:\sb")));
        assert_eq!(scan_test_root(&args(&[r"--test-root=C:\sb", "/BAD"])), Some(PathBuf::from(r"C:\sb")));
        assert_eq!(scan_test_root(&args(&["/VERYSILENT"])), None);
    }

    #[test]
    fn forwarded_arguments_are_absolute() {
        let args = parse(["--test-root", r".\sb", r"/DIR=.\app", "/LOG=u.log", "/VERYSILENT"].map(OsString::from)).unwrap();
        let forwarded = args.forwarded().unwrap();
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(forwarded[1], cwd.join("sb").into_os_string());
        assert!(forwarded.iter().any(|arg| *arg == OsString::from(format!("/DIR={}", cwd.join("app").display()))));
        assert!(forwarded.iter().any(|arg| *arg == OsString::from(format!("/LOG={}", cwd.join("u.log").display()))));
    }

    #[test]
    fn a_missing_test_root_value_is_a_parse_error() {
        assert!(parse(["--test-root"].map(OsString::from)).is_err());
        assert!(parse(["--test-root", r"C:\sb", "--test-root"].map(OsString::from)).is_err());
    }

    #[test]
    fn log_outside_the_test_root_is_ignored() {
        let root = std::env::temp_dir().join(format!("LanternaSetupTest-log-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("LanternaSetupTest-outside-{}.log", std::process::id()));
        let _ = open_log(Some(outside.as_os_str()), Some(&root));
        assert!(!outside.exists());
        assert!(root.join("Lanterna-Setup.log").exists());
        let log = std::fs::read(root.join("Lanterna-Setup.log")).unwrap();
        assert!(log.starts_with(b"\xEF\xBB\xBF"), "a new log must start with a UTF-8 BOM");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
