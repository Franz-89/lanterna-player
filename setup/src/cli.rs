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

fn open_log(path: Option<&OsStr>, test_root: Option<&std::path::Path>) -> io::Result<()> {
    let default = test_root.map_or_else(std::env::temp_dir, std::path::Path::to_path_buf)
        .join("Lanterna-Setup.log");
    if let Some(root) = test_root {
        std::fs::create_dir_all(root)?;
    }
    let path = path.map_or(default.as_path(), std::path::Path::new);
    let file = OpenOptions::new().create(true).append(true).open(path)
        .map_err(|error| io::Error::new(error.kind(), format!("Cannot open log {}: {error}", path.display())))?;
    log::set_boxed_logger(Box::new(FileLog(Mutex::new(file)))).map_err(io::Error::other)?;
    log::set_max_level(log::LevelFilter::Info);
    Ok(())
}

pub fn run(action: impl FnOnce(Args) -> io::Result<()>) -> ExitCode {
    let args = parse(std::env::args_os().skip(1));
    let path = args.as_ref().ok().and_then(|args| args.log.as_deref()).map(std::path::Path::as_os_str);
    let test_root = args.as_ref().ok().and_then(|args| args.test_root.as_deref());
    let result = open_log(path, test_root).and_then(|()| args.and_then(action));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error}");
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
