//! Automatic updates for Windows: GitHub Releases feed check, streaming SHA-256 verification
//! via BCrypt, WinHTTP downloads, persistent update state, and silent install on exit.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OBJECT_LENGTH, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptGetProperty, BCryptHashData, BCryptOpenAlgorithmProvider,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTF_USESHOWWINDOW,
    STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, PWSTR, w};

use crate::util::wide;

const DEFAULT_FEED_URL: &str = "https://api.github.com/repos/Franz-89/lanterna-player/releases/latest";
const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const HTTP_TIMEOUT_MS: i32 = 15_000;
const MAX_FEED_BYTES: usize = 1024 * 1024;
const MAX_INSTALLER_BYTES: usize = 200 * 1024 * 1024;
const HASH_BUF_BYTES: usize = 1024 * 1024;
const STATE_FILE: &str = "state.toml";

/// Serializes reads/writes of `updates/state.toml` across background tasks.
static STATE_LOCK: Mutex<()> = Mutex::new(());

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

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, &[hi_b, lo_b]) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(hi_b)?;
        let lo = hex_nibble(lo_b)?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode_hex(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// True when at least 24 hours have passed since `last_check` (or no check has run yet).
pub fn check_due(now: u64, last_check: Option<u64>) -> bool {
    match last_check {
        None => true,
        Some(prev) => now.saturating_sub(prev) >= CHECK_INTERVAL_SECS,
    }
}

/// Computes the SHA-256 digest of a file using Windows BCrypt (streaming with a 1 MiB buffer).
pub fn sha256_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let alg = BcryptAlg::open_sha256()?;
    let obj_len = alg.object_length()? as usize;
    let mut hash_obj = vec![0u8; obj_len];
    let hash = BcryptHash::create(&alg, &mut hash_obj)?;

    let mut buf = vec![0u8; HASH_BUF_BYTES];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n])?;
    }
    hash.finish()
}

struct BcryptAlg(BCRYPT_ALG_HANDLE);

impl BcryptAlg {
    fn open_sha256() -> io::Result<Self> {
        let mut handle = BCRYPT_ALG_HANDLE::default();
        // SAFETY: valid out-pointer and static algorithm identifier.
        let status = unsafe {
            BCryptOpenAlgorithmProvider(
                &mut handle,
                BCRYPT_SHA256_ALGORITHM,
                None,
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            )
        };
        status_to_io(status, "BCryptOpenAlgorithmProvider")?;
        Ok(Self(handle))
    }

    fn object_length(&self) -> io::Result<u32> {
        let mut len_bytes = [0u8; 4];
        let mut result_len = 0u32;
        // SAFETY: valid algorithm handle and output buffer for DWORD property.
        let status = unsafe {
            BCryptGetProperty(
                self.0.into(),
                BCRYPT_OBJECT_LENGTH,
                Some(&mut len_bytes),
                &mut result_len,
                0,
            )
        };
        status_to_io(status, "BCryptGetProperty")?;
        Ok(u32::from_ne_bytes(len_bytes))
    }
}

impl Drop for BcryptAlg {
    fn drop(&mut self) {
        // SAFETY: closing a handle opened by `BCryptOpenAlgorithmProvider`.
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}

struct BcryptHash(BCRYPT_HASH_HANDLE);

impl BcryptHash {
    fn create(alg: &BcryptAlg, obj_buf: &mut [u8]) -> io::Result<Self> {
        let mut handle = BCRYPT_HASH_HANDLE::default();
        // SAFETY: valid algorithm handle and hash-object buffer outliving `BcryptHash`.
        let status = unsafe { BCryptCreateHash(alg.0, &mut handle, Some(obj_buf), None, 0) };
        status_to_io(status, "BCryptCreateHash")?;
        Ok(Self(handle))
    }

    fn update(&self, data: &[u8]) -> io::Result<()> {
        // SAFETY: valid hash handle and input slice.
        let status = unsafe { BCryptHashData(self.0, data, 0) };
        status_to_io(status, "BCryptHashData")
    }

    fn finish(self) -> io::Result<[u8; 32]> {
        let mut digest = [0u8; 32];
        // SAFETY: valid hash handle and 32-byte digest buffer.
        let status = unsafe { BCryptFinishHash(self.0, &mut digest, 0) };
        status_to_io(status, "BCryptFinishHash")?;
        Ok(digest)
    }
}

impl Drop for BcryptHash {
    fn drop(&mut self) {
        // SAFETY: destroying a handle created by `BCryptCreateHash`.
        unsafe {
            let _ = BCryptDestroyHash(self.0);
        }
    }
}

fn status_to_io(status: windows::Win32::Foundation::NTSTATUS, what: &str) -> io::Result<()> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{what} failed: 0x{:08x}", status.0 as u32)))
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
pub fn check_and_download(data_dir: &Path) {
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
    if !check_due(now, last_check) {
        log::info!("update check skipped: last check was recent");
        return;
    }

    let (url, local_override) = feed_url();
    let result = fetch_and_stage(&updates, &url, local_override, running, &running_str, already_pending.as_deref());

    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = State::load(&updates);
    state.last_check = Some(last_check_to_store(now, result.is_ok()));
    match result {
        Ok(Some((ver, sha_hex))) => {
            state.pending = Some(ver);
            state.pending_sha256 = Some(sha_hex);
        }
        Ok(None) => {}
        Err(e) => log::warn!("update check failed: {e}"),
    }
    if let Err(e) = state.save(&updates) {
        log::warn!("cannot save update state: {e}");
    }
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
    http_get(feed_url, running_str, Some("application/vnd.github+json"), MAX_FEED_BYTES, &mut body)?;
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
        http_get(&release.url, running_str, None, MAX_INSTALLER_BYTES, &mut part)?;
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

// ---------------------------------------------------------------------------- WinHTTP

#[derive(Debug, PartialEq, Eq)]
struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str) -> Option<ParsedUrl> {
    let (https, rest, default_port) = if let Some(r) = url.strip_prefix("https://") {
        (true, r, 443u16)
    } else {
        let r = url.strip_prefix("http://")?;
        (false, r, 80u16)
    };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) if rest.as_bytes()[idx] == b'/' => (&rest[..idx], rest[idx..].to_string()),
        Some(idx) => (&rest[..idx], format!("/{}", &rest[idx..])),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let host = &after_open[..close];
        let rem = &after_open[close + 1..];
        let port = if let Some(p) = rem.strip_prefix(':') { p.parse::<u16>().ok()? } else if rem.is_empty() { default_port } else { return None };
        (host, port)
    } else if let Some((h, p)) = authority.split_once(':') {
        (h, p.parse::<u16>().ok()?)
    } else {
        (authority, default_port)
    };
    if host.is_empty() {
        return None;
    }
    Some(ParsedUrl {
        https,
        host: host.to_string(),
        port,
        path_and_query,
    })
}

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: closing a handle returned by WinHttpOpen/Connect/OpenRequest.
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn http_get(
    url: &str,
    version: &str,
    accept: Option<&str>,
    max_bytes: usize,
    sink: &mut impl Write,
) -> Result<(), String> {
    let parsed = parse_url(url).ok_or_else(|| format!("invalid URL: {url}"))?;
    let user_agent = wide(&format!("Lanterna/{version}"));
    // SAFETY: WinHTTP calls with NUL-terminated UTF-16 strings and handles guarded by RAII Drop.
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(user_agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err(format!("WinHttpOpen failed: {}", windows::core::Error::from_thread()));
        }
        let session = WinHttpHandle(session);
        WinHttpSetTimeouts(session.0, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS)
            .map_err(|e| format!("WinHttpSetTimeouts failed: {e}"))?;

        let host_w = wide(&parsed.host);
        let connect = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            return Err(format!("WinHttpConnect failed: {}", windows::core::Error::from_thread()));
        }
        let connect = WinHttpHandle(connect);

        let path_w = wide(&parsed.path_and_query);
        let flags = if parsed.https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if req.is_null() {
            return Err(format!("WinHttpOpenRequest failed: {}", windows::core::Error::from_thread()));
        }
        let req = WinHttpHandle(req);

        if let Some(accept_val) = accept {
            let hdr_w = wide(&format!("Accept: {accept_val}\r\n"));
            WinHttpAddRequestHeaders(req.0, &hdr_w[..hdr_w.len() - 1], WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE)
                .map_err(|e| format!("WinHttpAddRequestHeaders failed: {e}"))?;
        }

        WinHttpSendRequest(req.0, None, None, 0, 0, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("WinHttpQueryHeaders(status) failed: {e}"))?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP status {status}"));
        }

        let mut content_len = 0u32;
        let mut content_len_size = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut content_len).cast::<c_void>()),
            &mut content_len_size,
            std::ptr::null_mut(),
        )
        .is_ok()
            && content_len as usize > max_bytes
        {
            return Err(format!("response too large ({content_len} bytes > {max_bytes})"));
        }

        let mut total = 0usize;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
            if avail == 0 {
                break;
            }
            let mut remaining = avail as usize;
            while remaining > 0 {
                let to_read = remaining.min(buf.len());
                let mut read = 0u32;
                WinHttpReadData(req.0, buf.as_mut_ptr().cast::<c_void>(), to_read as u32, &mut read)
                    .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
                if read == 0 {
                    break;
                }
                let n = read as usize;
                total = total.saturating_add(n);
                if total > max_bytes {
                    return Err(format!("response exceeded {max_bytes} bytes"));
                }
                sink.write_all(&buf[..n]).map_err(|e| format!("write failed: {e}"))?;
                remaining -= n;
            }
        }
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
    fn sha256_matches_known_vectors() {
        let dir = std::env::temp_dir().join(format!("lanterna-sha-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let abc = dir.join("abc.bin");
        std::fs::write(&abc, b"abc").unwrap();
        let digest = sha256_file(&abc).unwrap();
        assert_eq!(
            encode_hex(&digest),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_dir_all(&dir);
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
    fn parses_urls_for_winhttp() {
        assert_eq!(
            parse_url("https://api.github.com/repos/Franz-89/lanterna-player/releases/latest"),
            Some(ParsedUrl {
                https: true,
                host: "api.github.com".into(),
                port: 443,
                path_and_query: "/repos/Franz-89/lanterna-player/releases/latest".into(),
            })
        );
        assert_eq!(
            parse_url("http://127.0.0.1:8080/feed.json?x=1"),
            Some(ParsedUrl {
                https: false,
                host: "127.0.0.1".into(),
                port: 8080,
                path_and_query: "/feed.json?x=1".into(),
            })
        );
        assert_eq!(parse_url("ftp://example.com/a"), None);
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
