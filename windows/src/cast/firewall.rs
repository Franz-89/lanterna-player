//! Windows Firewall helper for DLNA casting: a read-only status query (COM) and a one-prompt UAC
//! request that adds an inbound allow rule for the player (the per-user install cannot do it at
//! install time). The cast flow in `cast/` calls them before the TV may read from Lanterna.

use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_FAILED, WAIT_TIMEOUT};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::WindowsFirewall::{INetFwPolicy2, INetFwRule, NetFwPolicy2};
use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager};
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
    CoInitializeEx, CoUninitialize, IDispatch,
};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::System::Variant::{VARIANT, VariantClear};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{GUID, Interface, PCWSTR};

use lanterna_kit::platform::system::{FIREWALL_RULE_NAME, system_tool, system32};

use crate::platform::util::wide;

/// Name of the inbound rule added by [`request_allow`] and removed by Setup's uninstall.
const RULE_NAME: &str = FIREWALL_RULE_NAME;

/// How long one wait for the elevated command lasts before the stop flag is looked at again.
const WAIT_SLICE_MS: u32 = 200;

/// Outcome of [`status`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirewallStatus {
    /// Inbound traffic to the player is allowed (rule present, or firewall off for the profile).
    Allowed,
    /// No applicable allow rule: the TV's connections would be blocked.
    NotAllowed,
    /// The interface towards the TV is on a Public network, where the private-profile rule does not apply.
    PublicNetwork,
    /// The state could not be determined.
    Unknown(String),
}

const PROFILE_DOMAIN: i32 = 1;
const PROFILE_PRIVATE: i32 = 2;
const PROFILE_PUBLIC: i32 = 4;
const PROTO_TCP: i32 = 6;
const PROTO_UDP: i32 = 17;
const PROTO_ANY: i32 = 256;

/// The fields of a firewall rule that matter for the check (values as the COM API reports them).
#[derive(Debug, Clone)]
pub struct RuleInfo {
    pub app_path: String,
    pub inbound: bool,
    pub allow: bool,
    pub enabled: bool,
    /// `NET_FW_PROFILE_TYPE2` bitmask (domain 1, private 2, public 4; `0x7FFFFFFF` = all).
    pub profiles: i32,
    /// IANA protocol number, 256 = any.
    pub protocol: i32,
}

/// True when the enabled inbound allow rules for `exe` cover TCP and UDP on at least one profile of
/// `needed`, and no enabled inbound block rule for `exe` covers `needed` (blocks win in Windows).
pub fn rules_allow(rules: &[RuleInfo], exe: &str, needed: i32) -> bool {
    let mine = |r: &&RuleInfo| {
        r.enabled && r.inbound && r.app_path.eq_ignore_ascii_case(exe) && r.profiles & needed != 0
    };
    if rules.iter().filter(mine).any(|r| !r.allow) {
        return false;
    }
    let (mut tcp, mut udp) = (false, false);
    for r in rules.iter().filter(mine).filter(|r| r.allow) {
        tcp |= r.protocol == PROTO_ANY || r.protocol == PROTO_TCP;
        udp |= r.protocol == PROTO_ANY || r.protocol == PROTO_UDP;
    }
    tcp && udp
}

/// Command line (after `cmd.exe`) that deletes every inbound rule of this program (our older allow
/// rule, and the block rules Windows creates when a firewall prompt is cancelled: a block rule wins
/// over an allow rule) and adds the new allow rule, limited to the local subnet. Rules are matched by
/// program, not by name, so another copy of Lanterna in another folder keeps its own rule.
fn add_rule_arguments(exe: &str) -> Result<String, String> {
    if exe.is_empty() || exe.contains('"') || exe.contains('%') || exe.contains('\0') {
        return Err(format!("unsupported characters in the program path: {exe}"));
    }
    Ok(format!(
        "/d /s /c \"netsh advfirewall firewall delete rule name=all dir=in program=\"{exe}\" >nul 2>&1 & netsh advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow program=\"{exe}\" enable=yes profile=private,domain protocol=any remoteip=localsubnet\""
    ))
}

/// Adds the allow rule behind a single UAC prompt. `Ok(false)` when the user declined the prompt or
/// `cancel` was set while it was open (the elevated command is then left to finish on its own).
pub fn request_allow(exe: &Path, cancel: &AtomicBool) -> windows::core::Result<bool> {
    let exe = exe.to_string_lossy();
    let args = add_rule_arguments(&exe)
        .map_err(|m| windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, m))?;
    let verb = wide("runas");
    // By full path and from System32: a bare name is looked up in the current folder first.
    let file = wide(&system_tool("cmd.exe").to_string_lossy());
    let dir = wide(&system32().to_string_lossy());
    let params = wide(&args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the wide strings it points to outlive the call.
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            return Ok(false);
        }
        return Err(e);
    }
    let process = info.hProcess;
    if process.is_invalid() {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            "no process handle from ShellExecuteEx",
        ));
    }
    // SAFETY: `process` is a valid handle owned by us (SEE_MASK_NOCLOSEPROCESS); closed below.
    let result = unsafe {
        let waited = loop {
            let waited = WaitForSingleObject(process, WAIT_SLICE_MS);
            if waited != WAIT_TIMEOUT {
                break waited;
            }
            if cancel.load(Ordering::SeqCst) {
                let _ = CloseHandle(process);
                return Ok(false);
            }
        };
        let mut code = 1u32;
        let got = waited != WAIT_FAILED && GetExitCodeProcess(process, &mut code).is_ok();
        let _ = CloseHandle(process);
        if got {
            Ok(code)
        } else {
            Err(windows::core::Error::from_thread())
        }
    }?;
    if result == 0 {
        Ok(true)
    } else {
        Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            format!("netsh failed with exit code {result}"),
        ))
    }
}

/// Firewall state for `exe`, given the local address of the interface towards the TV. Read-only.
pub fn status(exe: &Path, local_ip: Option<IpAddr>) -> FirewallStatus {
    // SAFETY: COM is initialised for this call only and uninitialised only when we initialised it.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let out = status_inner(&exe.to_string_lossy(), local_ip);
        if com {
            CoUninitialize();
        }
        out
    }
}

unsafe fn status_inner(exe: &str, local_ip: Option<IpAddr>) -> FirewallStatus {
    let result: windows::core::Result<FirewallStatus> = (|| unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(
            &NetFwPolicy2,
            None,
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
        )?;
        let current = policy.CurrentProfileTypes()?;
        let category = local_ip.and_then(network_category);
        let needed = match category {
            Some(NetCategory::Public) => PROFILE_PUBLIC,
            Some(NetCategory::Private) => PROFILE_PRIVATE,
            Some(NetCategory::Domain) => PROFILE_DOMAIN,
            None => current,
        };
        let any_enabled = [PROFILE_DOMAIN, PROFILE_PRIVATE, PROFILE_PUBLIC]
            .into_iter()
            .filter(|p| needed & p != 0)
            .any(|p| {
                policy
                    .get_FirewallEnabled(
                        windows::Win32::NetworkManagement::WindowsFirewall::NET_FW_PROFILE_TYPE2(p),
                    )
                    .map(|b| b.as_bool())
                    .unwrap_or(true)
            });
        if !any_enabled {
            return Ok(FirewallStatus::Allowed);
        }
        let rules = read_rules(&policy, exe)?;
        if rules_allow(&rules, exe, needed) {
            Ok(FirewallStatus::Allowed)
        } else if category == Some(NetCategory::Public) {
            Ok(FirewallStatus::PublicNetwork)
        } else {
            Ok(FirewallStatus::NotAllowed)
        }
    })();
    result.unwrap_or_else(|e| FirewallStatus::Unknown(e.to_string()))
}

/// Rules whose program matches `exe` (the rest are skipped to keep the list small).
unsafe fn read_rules(policy: &INetFwPolicy2, exe: &str) -> windows::core::Result<Vec<RuleInfo>> {
    let mut out = Vec::new();
    unsafe {
        let enumerator: IEnumVARIANT = policy.Rules()?._NewEnum()?.cast()?;
        loop {
            let mut item = [VARIANT::default()];
            let mut fetched = 0u32;
            let _ = enumerator.Next(&mut item, &mut fetched);
            if fetched == 0 {
                break;
            }
            let dispatch: Option<IDispatch> =
                (*item[0].Anonymous.Anonymous.Anonymous.pdispVal).clone();
            let _ = VariantClear(&mut item[0]);
            let Some(rule) = dispatch.and_then(|d| d.cast::<INetFwRule>().ok()) else {
                continue;
            };
            let Ok(app) = rule.ApplicationName() else {
                continue;
            };
            let app = String::from_utf16_lossy(&app);
            if !app.eq_ignore_ascii_case(exe) {
                continue;
            }
            out.push(RuleInfo {
                app_path: app,
                inbound: rule.Direction().map(|d| d.0 == 1).unwrap_or(false),
                allow: rule.Action().map(|a| a.0 == 1).unwrap_or(false),
                enabled: rule.Enabled().map(|b| b.as_bool()).unwrap_or(false),
                profiles: rule.Profiles().unwrap_or(0),
                protocol: rule.Protocol().unwrap_or(PROTO_ANY),
            });
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NetCategory {
    Public,
    Private,
    Domain,
}

/// Category of the network the adapter owning `ip` is connected to, `None` when undeterminable.
fn network_category(ip: IpAddr) -> Option<NetCategory> {
    let adapter = adapter_guid(ip)?;
    // SAFETY: plain COM calls on interfaces we own.
    unsafe {
        let manager: INetworkListManager = CoCreateInstance(
            &NetworkListManager,
            None,
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
        )
        .ok()?;
        let connections = manager.GetNetworkConnections().ok()?;
        loop {
            let mut slot = [None];
            let mut fetched = 0u32;
            let _ = connections.Next(&mut slot, Some(&mut fetched));
            let conn = slot[0].take().filter(|_| fetched > 0)?;
            if conn.GetAdapterId().ok()? == adapter {
                return match conn.GetNetwork().ok()?.GetCategory().ok()?.0 {
                    0 => Some(NetCategory::Public),
                    1 => Some(NetCategory::Private),
                    2 => Some(NetCategory::Domain),
                    _ => None,
                };
            }
        }
    }
}

/// Interface GUID of the adapter that has `ip` among its unicast addresses.
fn adapter_guid(ip: IpAddr) -> Option<GUID> {
    let family = match ip {
        IpAddr::V4(_) => AF_INET,
        IpAddr::V6(_) => AF_INET6,
    };
    let _ = AF_UNSPEC;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..4 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let head = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `buf` is at least `size` bytes and 8-aligned.
        let rc =
            unsafe { GetAdaptersAddresses(family.0 as u32, flags, None, Some(head), &mut size) };
        match rc {
            0 => break,
            111 => continue, // ERROR_BUFFER_OVERFLOW: `size` now holds the needed length
            _ => return None,
        }
    }
    let mut adapter = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: walks the linked list the OS wrote into `buf`, which is alive for the whole walk.
    unsafe {
        while !adapter.is_null() {
            let a = &*adapter;
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let sock = (*u).Address.lpSockaddr;
                if !sock.is_null() && sockaddr_ip(sock) == Some(ip) {
                    let name = a.AdapterName.to_string().ok()?;
                    return GUID::try_from(name.trim_matches(|c| c == '{' || c == '}')).ok();
                }
                u = (*u).Next;
            }
            adapter = a.Next;
        }
    }
    None
}

unsafe fn sockaddr_ip(
    sock: *const windows::Win32::Networking::WinSock::SOCKADDR,
) -> Option<IpAddr> {
    // SAFETY: the family field decides which concrete sockaddr the pointer refers to.
    unsafe {
        match (*sock).sa_family {
            f if f == AF_INET => Some(IpAddr::from(
                (*sock.cast::<SOCKADDR_IN>())
                    .sin_addr
                    .S_un
                    .S_addr
                    .to_ne_bytes(),
            )),
            f if f == AF_INET6 => Some(IpAddr::from(
                (*sock.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte,
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
