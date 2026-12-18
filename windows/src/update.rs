//! Automatic updates for Windows: GitHub Releases feed check, streaming SHA-256 verification
//! via BCrypt, WinHTTP downloads, persistent update state, and silent install on exit.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTF_USESHOWWINDOW,
    STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, PWSTR, w};

use crate::download::{decode_hex_32, encode_hex, http_get, sha256_file};
use crate::util::wide;

const DEFAULT_FEED_URL: &str = "https://api.github.com/repos/Franz-89/lanterna-player/releases/latest";
const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const MAX_FEED_BYTES: u64 = 1024 * 1024;
const MAX_INSTALLER_BYTES: u64 = 200 * 1024 * 1024;
const STATE_FILE: &str = "state.toml";

/// Serializes reads/writes of `updates/state.toml` across background tasks.
static STATE_LOCK: Mutex<()> = Mutex::new(());
/// Held for a whole feed check, so an automatic and a manual check never download at once.
static CHECK_LOCK: Mutex<()> = Mutex::new(());

/// How a feed check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// The last check was recent and the check was not forced.
    Skipped,
    /// The running version is the latest.
    UpToDate,
    /// A newer version (the text) is downloaded, verified and waits for the installer to run.
    Ready(String),
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: (u32, u32, u32),
    pub url: String,
    pub sha256: [u8; 32],
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    last_check: Option<u64>,
    last_version: Option<String>,
    pending: Option<String>,
    pending_sha256: Option<String>,
}

/// Parses `"v0.2.0"` or `"0.2.0"` into `(major, minor, patch)`. Pre-release tags containing `'-'`
/// are ignored (`None`).
pub fn parse_version(tag: &str) -> Option<(u32, u32, u32)> {
    let tag = tag.trim();
    if tag.contains('-') {
        return None;
    }
    let s = tag.strip_prefix('v').unwrap_or(tag);
    let mut parts = s.split('.');
    let major = parse_part(parts.next()?)?;
    let minor = parse_part(parts.next()?)?;
    let patch = parse_part(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn parse_part(part: &str) -> Option<u32> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

pub fn format_version(v: (u32, u32, u32)) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

fn installer_name(v: (u32, u32, u32)) -> String {
    format!("Lanterna-Setup-{}.{}.{}-x64.exe", v.0, v.1, v.2)
}

/// Parses a GitHub "latest release" JSON payload, selecting the Windows x64 installer asset and
/// its SHA-256 digest.
pub fn parse_release(json: &str) -> Option<Release> {
    let root: serde_json::Value = serde_json::from_str(json).ok()?;
    let obj = root.as_object()?;
    if obj.get("draft").and_then(|v| v.as_bool()).unwrap_or(false)
        || obj.get("prerelease").and_then(|v| v.as_bool()).unwrap_or(false)
    {
        return None;
    }
    let tag = obj.get("tag_name")?.as_str()?;
    let version = parse_version(tag)?;
    let expected_name = installer_name(version);
    let assets = obj.get("assets")?.as_array()?;
    for asset in assets {
        let Some(a) = asset.as_object() else { continue };
        let Some(name) = a.get("name").and_then(|v| v.as_str()) else { continue };
        if name != expected_name {
            continue;
        }
        let url = a.get("browser_download_url").and_then(|v| v.as_str())?.trim();
        if url.is_empty() {
            return None;
        }
        let digest = a.get("digest").and_then(|v| v.as_str())?;
        let sha256 = parse_sha256_digest(digest)?;
        return Some(Release {
            version,
            url: url.to_string(),
            sha256,
            name: name.to_string(),
        });
    }
    None
}

fn parse_sha256_digest(digest: &str) -> Option<[u8; 32]> {
    let hex = digest.strip_prefix("sha256:")?;
    decode_hex_32(hex)
}

/// True when at least 24 hours have passed since `last_check` (or no check has run yet).
pub fn check_due(now: u64, last_check: Option<u64>) -> bool {
    match last_check {
        None => true,
        Some(prev) => now.saturating_sub(prev) >= CHECK_INTERVAL_SECS,
    }
}

/// Reads `HKCU\Software\Lanterna\AutoUpdate` (DWORD). Returns `None` if missing or unreadable.
pub fn read_registry_auto_update() -> Option<bool> {
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: reading a DWORD value from HKCU with a properly sized stack buffer.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Lanterna"),
            w!("AutoUpdate"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut val).cast::<c_void>()),
            Some(&mut size),
        )
    };
    (err == ERROR_SUCCESS).then_some(val != 0)
}

/// Effective auto-update setting: user setting if set, else installer registry value, else on.
pub fn is_enabled(setting: Option<bool>, registry: Option<bool>) -> bool {
    setting.or(registry).unwrap_or(true)
}

fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

fn running_version() -> (u32, u32, u32) {
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var("LANTERNA_UPDATE_VERSION").ok().and_then(|s| parse_version(&s)) {
        return v;
    }
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or((0, 1, 0))
}

fn feed_url() -> (String, bool) {
    #[cfg(debug_assertions)]
    if let Ok(override_url) = std::env::var("LANTERNA_UPDATE_FEED")
        && override_url.starts_with("http://127.0.0.1:")
    {
        return (override_url, true);
    }
    (DEFAULT_FEED_URL.to_string(), false)
}

const DOWNLOAD_URL_PREFIX: &str = "https://github.com/Franz-89/lanterna-player/releases/download/";

/// Download URLs accepted outside the local test override.
fn download_url_allowed(url: &str, local_override: bool) -> bool {
    url.starts_with(DOWNLOAD_URL_PREFIX) || (local_override && url.starts_with("http://127.0.0.1:"))
}

/// Value stored as `last_check`: the real time after a successful check, or 23 h earlier after a
/// failed one so the next attempt happens about an hour later.
fn last_check_to_store(now: u64, check_ok: bool) -> u64 {
    if check_ok { now } else { now.saturating_sub(CHECK_INTERVAL_SECS - 3600) }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl State {
    fn load(updates: &Path) -> Self {
        let path = updates.join(STATE_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                log::warn!("cannot read {}: {e}", path.display());
                Self::default()
            }
        }
    }

    fn save(&self, updates: &Path) -> io::Result<()> {
        std::fs::create_dir_all(updates)?;
        let path = updates.join(STATE_FILE);
        let tmp = updates.join(format!("state.toml.{}.tmp", std::process::id()));
        std::fs::write(&tmp, self.serialize().as_bytes())?;
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }

    fn parse(text: &str) -> Self {
        let mut st = Self::default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let key = k.trim();
            let val = v.trim();
            match key {
                "last_check" => st.last_check = val.parse::<u64>().ok(),
                "last_version" => st.last_version = parse_toml_string(val),
                "pending" => st.pending = parse_toml_string(val),
                "pending_sha256" => st.pending_sha256 = parse_toml_string(val),
                _ => {}
            }
        }
        st
    }

    fn serialize(&self) -> String {
        let mut out = String::new();
        if let Some(t) = self.last_check {
            out.push_str(&format!("last_check = {t}\n"));
        }
        if let Some(v) = &self.last_version {
            out.push_str(&format!("last_version = \"{}\"\n", escape_toml(v)));
        }
        if let Some(p) = &self.pending {
            out.push_str(&format!("pending = \"{}\"\n", escape_toml(p)));
        }
        if let Some(s) = &self.pending_sha256 {
            out.push_str(&format!("pending_sha256 = \"{}\"\n", escape_toml(s)));
        }
        out
    }
}

fn escape_toml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

fn parse_toml_string(v: &str) -> Option<String> {
    if let Some(inner) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next()? {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).map(str::to_string)
}

/// Checks `last_version` in `state.toml` against the running version and updates it.
/// Returns `Some("x.y.z")` when `last_version` was previously set and the running version is newer.
pub fn check_startup_version(data_dir: &Path) -> Option<String> {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let updates = updates_dir(data_dir);
    let mut state = State::load(&updates);
    let running = running_version();
    let running_str = format_version(running);
    let upgraded = state
        .last_version
        .as_deref()
        .and_then(parse_version)
        .is_some_and(|prev| running > prev);
    if state.last_version.as_deref() != Some(&running_str) {
        state.last_version = Some(running_str.clone());
        if let Err(e) = state.save(&updates) {
            log::warn!("cannot save update state: {e}");
        }
    }
    upgraded.then_some(running_str)
}

/// Checks the update feed (if 24 h have elapsed since `last_check`), downloads any newer installer
/// to `.part`, verifies SHA-256, promotes it to `.exe`, and records `pending` in `state.toml`.
/// `force` skips the 24 h wait (a check the user asked for).
pub fn check_and_download(data_dir: &Path, force: bool) -> CheckOutcome {
    let _check = CHECK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let updates = updates_dir(data_dir);
    let running = running_version();
    let running_str = format_version(running);
    let now = unix_now();

    let (last_check, already_pending) = {
        let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let state = State::load(&updates);
        (state.last_check, state.pending.clone())
    };
    // Remove leftovers (already launched installers, interrupted `.part` files) except the one
    // that is still pending.
    let keep = already_pending.as_deref().and_then(parse_version).map(installer_name);
    cleanup_other_installers(&updates, keep.as_deref());
    if !force && !check_due(now, last_check) {
        log::info!("update check skipped: last check was recent");
        return CheckOutcome::Skipped;
    }

    let (url, local_override) = feed_url();
    let result = fetch_and_stage(&updates, &url, local_override, running, &running_str, already_pending.as_deref());

    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = State::load(&updates);
    state.last_check = Some(last_check_to_store(now, result.is_ok()));
    let outcome = match result {
        Ok(Some((ver, sha_hex))) => {
            state.pending = Some(ver.clone());
            state.pending_sha256 = Some(sha_hex);
            CheckOutcome::Ready(ver)
        }
        Ok(None) => CheckOutcome::UpToDate,
        Err(e) => {
            log::warn!("update check failed: {e}");
            CheckOutcome::Failed
        }
    };
    if let Err(e) = state.save(&updates) {
        log::warn!("cannot save update state: {e}");
    }
    outcome
}

fn fetch_and_stage(
    updates: &Path,
    feed_url: &str,
    local_override: bool,
    running: (u32, u32, u32),
    running_str: &str,
    already_pending: Option<&str>,
) -> Result<Option<(String, String)>, String> {
    let mut body = Vec::new();
    http_get(feed_url, running_str, Some("application/vnd.github+json"), MAX_FEED_BYTES, &mut body, &mut |_, _| true)?;
    let json = std::str::from_utf8(&body).map_err(|e| format!("invalid UTF-8 in feed: {e}"))?;
    let Some(release) = parse_release(json) else {
        log::info!("no applicable release in feed");
        return Ok(None);
    };
    if release.version <= running {
        log::info!("no update available (running {}, latest {})", running_str, format_version(release.version));
        return Ok(None);
    }
    if !download_url_allowed(&release.url, local_override) {
        return Err(format!("disallowed download URL: {}", release.url));
    }

    let ver_str = format_version(release.version);
    let exe_path = updates.join(&release.name);
    if already_pending == Some(ver_str.as_str())
        && exe_path.exists()
        && sha256_file(&exe_path).is_ok_and(|d| d == release.sha256)
    {
        log::info!("update {ver_str} already downloaded and verified");
        return Ok(Some((ver_str, encode_hex(&release.sha256))));
    }

    std::fs::create_dir_all(updates).map_err(|e| format!("cannot create updates dir: {e}"))?;
    let part_path = updates.join(format!("{}.part", release.name));
    let download_res = (|| -> Result<(), String> {
        let mut part = File::create(&part_path).map_err(|e| format!("cannot create part file: {e}"))?;
        http_get(&release.url, running_str, None, MAX_INSTALLER_BYTES, &mut part, &mut |_, _| true)?;
        part.flush().map_err(|e| format!("cannot flush part file: {e}"))?;
        drop(part);

        let actual = sha256_file(&part_path).map_err(|e| format!("cannot hash downloaded installer: {e}"))?;
        if actual != release.sha256 {
            return Err(format!(
                "SHA-256 mismatch for {}: expected {}, got {}",
                release.name,
                encode_hex(&release.sha256),
                encode_hex(&actual)
            ));
        }
        if exe_path.exists() {
            let _ = std::fs::remove_file(&exe_path);
        }
        std::fs::rename(&part_path, &exe_path).map_err(|e| format!("cannot rename installer: {e}"))?;
        Ok(())
    })();

    if let Err(e) = download_res {
        let _ = std::fs::remove_file(&part_path);
        return Err(e);
    }

    cleanup_other_installers(updates, Some(&release.name));
    log::info!("downloaded and verified update {} ({})", ver_str, release.name);
    Ok(Some((ver_str, encode_hex(&release.sha256))))
}

fn cleanup_other_installers(updates: &Path, keep_name: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(updates) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if keep_name == Some(name) {
            continue;
        }
        if name.ends_with(".exe") || name.ends_with(".part") {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Runs on process exit after engine shutdown: if updates are enabled and a verified installer is
/// pending, re-verifies its SHA-256 and launches it silently without waiting. If updates were
/// disabled, removes any pending installer instead.
pub fn install_on_exit(data_dir: &Path, enabled: bool) {
    let updates = updates_dir(data_dir);
    let (pending, pending_sha) = {
        let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let state = State::load(&updates);
        (state.pending, state.pending_sha256)
    };

    if !enabled {
        log::info!("auto-update disabled; deleting update installers");
        cleanup_other_installers(&updates, None);
        if pending.is_some() {
            clear_pending(&updates);
        }
        return;
    }
    let Some(ver_str) = pending else { return };
    let Some(ver) = parse_version(&ver_str) else {
        log::warn!("invalid pending version {ver_str:?}");
        cleanup_other_installers(&updates, None);
        clear_pending(&updates);
        return;
    };
    if ver <= running_version() {
        log::info!("pending update {ver_str} is no longer newer than running version");
        cleanup_other_installers(&updates, None);
        clear_pending(&updates);
        return;
    }
    let installer = updates.join(installer_name(ver));
    if !installer.exists() {
        log::warn!("pending installer missing: {}", installer.display());
        clear_pending(&updates);
        return;
    }
    let Some(expected) = pending_sha.as_deref().and_then(decode_hex_32) else {
        log::warn!("missing or invalid pending SHA-256 for {ver_str}");
        let _ = std::fs::remove_file(&installer);
        clear_pending(&updates);
        return;
    };
    match sha256_file(&installer) {
        Ok(actual) if actual == expected => match launch_installer_detached(&installer) {
            Ok(()) => {
                log::info!("launched pending installer {}", installer.display());
                clear_pending(&updates);
            }
            Err(e) => log::warn!("cannot launch installer {}: {e}; will retry on next exit", installer.display()),
        },
        Ok(_) => {
            log::warn!("pending installer SHA-256 mismatch on exit: {}", installer.display());
            let _ = std::fs::remove_file(&installer);
            clear_pending(&updates);
        }
        Err(e) => {
            log::warn!("cannot verify pending installer {}: {e}; will retry on next exit", installer.display());
        }
    }
}

fn clear_pending(updates: &Path) {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = State::load(updates);
    state.pending = None;
    state.pending_sha256 = None;
    if let Err(e) = state.save(updates) {
        log::warn!("cannot save update state on exit: {e}");
    }
}

fn launch_installer_detached(installer: &Path) -> io::Result<()> {
    let cmd = format!("\"{}\" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-", installer.display());
    let mut cmd_wide = wide(&cmd);
    let mut si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_HIDE.0 as u16,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    // Never inherit the install folder as working folder: the installer renames it.
    let dir_wide = installer.parent().map(|dir| wide(&dir.to_string_lossy()));
    // SAFETY: valid mutable command buffer and initialized STARTUPINFOW / PROCESS_INFORMATION.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmd_wide.as_mut_ptr())),
            None,
            None,
            false,
            DETACHED_PROCESS | CREATE_NO_WINDOW,
            None,
            dir_wide.as_ref().map_or_else(PCWSTR::null, |dir| PCWSTR(dir.as_ptr())),
            &raw mut si,
            &raw mut pi,
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions_and_ignores_prereleases() {
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("1.12.304"), Some((1, 12, 304)));
        assert_eq!(parse_version("v0.2.0-rc1"), None);
        assert_eq!(parse_version("0.2.0-beta.1"), None);
        assert_eq!(parse_version("0.2"), None);
        assert_eq!(parse_version("0.2.0.1"), None);
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("v0.2.a"), None);
        assert!(parse_version("v0.2.0").unwrap() > parse_version("0.1.9").unwrap());
    }

    #[test]
    fn parses_github_release_json() {
        let sample = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","browser_download_url":"https://github.com/Franz-89/lanterna-player/releases/download/v0.2.0/Lanterna-Setup-0.2.0-x64.exe"}]}"#;
        let rel = parse_release(sample).expect("valid release");
        assert_eq!(rel.version, (0, 2, 0));
        assert_eq!(rel.name, "Lanterna-Setup-0.2.0-x64.exe");
        assert_eq!(
            rel.url,
            "https://github.com/Franz-89/lanterna-player/releases/download/v0.2.0/Lanterna-Setup-0.2.0-x64.exe"
        );
        assert_eq!(
            encode_hex(&rel.sha256),
            "d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4"
        );
    }

    #[test]
    fn rejects_prerelease_draft_missing_asset_and_bad_digest() {
        let prerelease = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":true,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","browser_download_url":"https://example.com/a.exe"}]}"#;
        assert_eq!(parse_release(prerelease), None);

        let draft = r#"{"tag_name":"v0.2.0","draft":true,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","browser_download_url":"https://example.com/a.exe"}]}"#;
        assert_eq!(parse_release(draft), None);

        let no_asset = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"other.zip","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","browser_download_url":"https://example.com/other.zip"}]}"#;
        assert_eq!(parse_release(no_asset), None);

        let bad_digest = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:nothex","browser_download_url":"https://example.com/a.exe"}]}"#;
        assert_eq!(parse_release(bad_digest), None);

        let missing_digest = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","browser_download_url":"https://example.com/a.exe"}]}"#;
        assert_eq!(parse_release(missing_digest), None);
    }

    #[test]
    fn check_due_respects_24_hours() {
        assert!(check_due(1_000_000, None));
        assert!(!check_due(1_000_000, Some(1_000_000)));
        assert!(!check_due(1_000_000, Some(1_000_000 - 86_399)));
        assert!(check_due(1_000_000, Some(1_000_000 - 86_400)));
        assert!(!check_due(500, Some(1_000)));
    }

    #[test]
    fn force_skips_the_24_hour_gate() {
        let dir = std::env::temp_dir().join(format!("lanterna-upd-force-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let updates = updates_dir(&dir);
        std::fs::create_dir_all(&updates).unwrap();
        let state = State { last_check: Some(unix_now()), ..State::default() };
        state.save(&updates).unwrap();
        // Not forced: the recent check wins and nothing is fetched.
        assert_eq!(check_and_download(&dir, false), CheckOutcome::Skipped);
        // Forced (debug builds only, where the feed can point at a closed local port): the feed is asked.
        #[cfg(debug_assertions)]
        {
            // SAFETY: no other test reads or writes this variable.
            unsafe { std::env::set_var("LANTERNA_UPDATE_FEED", "http://127.0.0.1:1/") };
            let outcome = check_and_download(&dir, true);
            unsafe { std::env::remove_var("LANTERNA_UPDATE_FEED") };
            assert_eq!(outcome, CheckOutcome::Failed);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_toml_roundtrips_and_ignores_unknown_keys() {
        let st = State {
            last_check: Some(1_700_000_000),
            last_version: Some("0.1.0".into()),
            pending: Some("0.2.0".into()),
            pending_sha256: Some("a".repeat(64)),
        };
        let text = st.serialize();
        assert_eq!(State::parse(&text), st);
        let with_extra = format!("# comment\nfuture = 123\n{text}");
        assert_eq!(State::parse(&with_extra), st);
    }

    #[test]
    fn failed_check_retries_in_about_an_hour() {
        let now = 1_000_000;
        assert_eq!(last_check_to_store(now, true), now);
        let stored = last_check_to_store(now, false);
        assert_eq!(stored, now - 23 * 3600);
        assert!(!check_due(now, Some(stored)));
        assert!(check_due(now + 3600, Some(stored)));
        assert_eq!(last_check_to_store(100, false), 0);
    }

    #[test]
    fn download_urls_are_restricted() {
        let good = "https://github.com/Franz-89/lanterna-player/releases/download/v0.2.0/Lanterna-Setup-0.2.0-x64.exe";
        assert!(download_url_allowed(good, false));
        assert!(!download_url_allowed("https://example.com/a.exe", false));
        assert!(!download_url_allowed("https://github.com/Other/repo/releases/download/v1/a.exe", false));
        assert!(!download_url_allowed("http://github.com/Franz-89/lanterna-player/releases/download/v1/a.exe", false));
        assert!(!download_url_allowed("http://127.0.0.1:8000/a.exe", false));
        assert!(download_url_allowed("http://127.0.0.1:8000/a.exe", true));
        assert!(!download_url_allowed("http://127.0.0.1.evil.com/a.exe", true));
    }

    #[test]
    fn effective_auto_update_precedence() {
        assert!(is_enabled(None, None));
        assert!(!is_enabled(None, Some(false)));
        assert!(is_enabled(None, Some(true)));
        assert!(is_enabled(Some(true), Some(false)));
        assert!(!is_enabled(Some(false), Some(true)));
    }

    #[test]
    fn startup_version_records_first_run_and_detects_upgrade() {
        let dir = std::env::temp_dir().join(format!("lanterna-upd-ver-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let updates = updates_dir(&dir);

        // First run: records current version with no notice.
        assert_eq!(check_startup_version(&dir), None);
        assert_eq!(State::load(&updates).last_version.as_deref(), Some(env!("CARGO_PKG_VERSION")));

        // Same version: no notice.
        assert_eq!(check_startup_version(&dir), None);

        // Older previous version: emits notice and updates state.
        let mut st = State::load(&updates);
        st.last_version = Some("0.0.1".into());
        st.save(&updates).unwrap();
        assert_eq!(check_startup_version(&dir).as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(State::load(&updates).last_version.as_deref(), Some(env!("CARGO_PKG_VERSION")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabling_updates_clears_pending_installer_on_exit() {
        let dir = std::env::temp_dir().join(format!("lanterna-upd-exit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let updates = updates_dir(&dir);
        std::fs::create_dir_all(&updates).unwrap();
        let installer = updates.join("Lanterna-Setup-9.9.9-x64.exe");
        std::fs::write(&installer, b"dummy").unwrap();
        let st = State {
            pending: Some("9.9.9".into()),
            pending_sha256: Some("0".repeat(64)),
            ..State::default()
        };
        st.save(&updates).unwrap();

        install_on_exit(&dir, false);
        assert!(!installer.exists());
        let after = State::load(&updates);
        assert_eq!(after.pending, None);
        assert_eq!(after.pending_sha256, None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
