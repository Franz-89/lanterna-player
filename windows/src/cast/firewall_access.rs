//! The step before anything listens on the LAN, on a worker thread: the explanation, the Windows prompt for the
//! firewall rule, the warning about a public network.

use super::Failure;
use super::firewall;
use super::firewall_step::{AllowOutcome, FirewallStep};
use super::firewall_step::{allow_outcome, allowed_after_prompt, firewall_step};
use crate::dialogs::{self, Buttons};
use crate::platform::util::wide;
use crate::strings::{self, Key};
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

/// Opens the network settings page of Windows.
fn open_network_settings() {
    let uri = wide("ms-settings:network-status");
    // SAFETY: NUL-terminated string outliving the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(uri.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub(crate) enum LanUse {
    Cast,
    Phone,
}

/// Shared preflight for any feature opening routes on the LAN listener.
pub(crate) fn firewall_access(
    owner: isize,
    exe: &Path,
    local_ip: Option<IpAddr>,
    cancel: &Arc<AtomicBool>,
    purpose: LanUse,
) -> Result<(), Failure> {
    if cancel.load(Ordering::SeqCst) {
        return Err(Failure::NotStarted);
    }
    let status = if local_ip.is_some_and(|ip| ip.is_loopback()) {
        firewall::FirewallStatus::Allowed
    } else {
        firewall::status(exe, local_ip)
    };
    log::info!("LAN firewall for {local_ip:?}: {status:?}");
    let step = firewall_step(&status);
    let owner = HWND(owner as *mut _);
    let (explain, public) = match purpose {
        LanUse::Cast => (Key::CastFirewallExplain, Key::CastPublicNetwork),
        LanUse::Phone => (Key::RemoteExplain, Key::RemotePublicNetwork),
    };
    if step == FirewallStep::WarnPublic {
        if dialogs::ask_unless_stopped(owner, strings::text(public), Buttons::YesNo, cancel)
            && !cancel.load(Ordering::SeqCst)
        {
            open_network_settings();
        }
        return Err(Failure::NotStarted);
    }
    if (step == FirewallStep::AskThenAllow || matches!(purpose, LanUse::Phone))
        && !dialogs::ask_unless_stopped(owner, strings::text(explain), Buttons::OkCancel, cancel)
    {
        return Err(Failure::NotStarted);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(Failure::NotStarted);
    }
    if step == FirewallStep::AskThenAllow {
        let result = firewall::request_allow(exe, cancel);
        if let Err(e) = &result {
            log::warn!("cannot add the LAN firewall rule: {e}");
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(Failure::NotStarted);
        }
        match allow_outcome(&result) {
            AllowOutcome::Proceed => {}
            AllowOutcome::Declined => return Err(Failure::FirewallDeclined),
            AllowOutcome::Failed => return Err(Failure::FirewallError),
        }
        let after = firewall::status(exe, local_ip);
        log::info!("LAN firewall rule added, status now {after:?}");
        if allowed_after_prompt(&after) == AllowOutcome::Failed {
            return Err(Failure::FirewallError);
        }
    }
    Ok(())
}
