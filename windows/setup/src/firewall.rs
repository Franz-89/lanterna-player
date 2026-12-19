//! Removes the inbound firewall rule the app adds for casting to a TV (see the app's cast
//! firewall module, which creates it). The rule lives in the machine-wide firewall, so removing it
//! needs administrator rights, while Setup itself runs as the user.

use std::io;
use std::process::Command;

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::PCWSTR;

use crate::win::wide;

/// Name of the rule. Must stay equal to `RULE_NAME` in `windows/src/cast/firewall.rs`.
const RULE_NAME: &str = "Lanterna (trasmissione alla TV)";

/// What the uninstall does about the rule.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// No rule, or nothing may be changed (sandbox): nothing to do.
    Nothing,
    /// Delete the rule from this process; works when Setup already runs as administrator.
    Delete,
    /// Delete the rule from an elevated helper behind one UAC prompt.
    DeleteElevated,
}

/// Decides from facts only. A silent uninstall never shows a prompt (it could hang a script), so
/// it deletes directly and leaves the rule when it lacks the rights.
pub(crate) fn decide(rule_exists: bool, is_admin: bool, may_prompt: bool) -> Action {
    match (rule_exists, is_admin, may_prompt) {
        (false, _, _) => Action::Nothing,
        (true, true, _) | (true, false, false) => Action::Delete,
        (true, false, true) => Action::DeleteElevated,
    }
}

/// Arguments of `netsh` that delete the rule by name.
pub(crate) fn delete_arguments() -> Vec<String> {
    vec![
        "advfirewall".into(),
        "firewall".into(),
        "delete".into(),
        "rule".into(),
        format!("name={RULE_NAME}"),
    ]
}

/// Arguments of `netsh` that list the rule; they succeed only when it exists (no rights needed).
pub(crate) fn show_arguments() -> Vec<String> {
    vec![
        "advfirewall".into(),
        "firewall".into(),
        "show".into(),
        "rule".into(),
        format!("name={RULE_NAME}"),
    ]
}

/// Parameters for `netsh` as one command-line string, for the elevated helper.
fn delete_parameters() -> String {
    format!("advfirewall firewall delete rule name=\"{RULE_NAME}\"")
}

fn netsh(args: &[String]) -> io::Result<bool> {
    let mut command = Command::new("netsh");
    command.args(args);
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(command.output()?.status.success())
}

fn rule_exists() -> bool {
    netsh(&show_arguments()).unwrap_or(false)
}

fn is_admin() -> bool {
    // `net session` needs administrator rights and succeeds only then.
    let mut command = Command::new("net");
    command.arg("session");
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.output().is_ok_and(|o| o.status.success())
}

fn delete_elevated() -> io::Result<bool> {
    let verb = wide("runas")?;
    let file = wide("netsh.exe")?;
    let params = wide(delete_parameters())?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the wide strings it points to outlive the call.
    if unsafe { ShellExecuteExW(&mut info) }.is_err() {
        // The user declined the prompt.
        return Ok(false);
    }
    let process = info.hProcess;
    if process.is_invalid() {
        return Ok(false);
    }
    // SAFETY: `process` is the handle ShellExecuteExW returned for us to close.
    let waited = unsafe { WaitForSingleObject(process, INFINITE) };
    let _ = unsafe { CloseHandle(process) };
    Ok(waited == WAIT_OBJECT_0)
}

/// Removes the rule when there is one. Never fails the uninstall: a rule that stays is only
/// logged (it allows nothing without the app, and the user can delete it in Windows Firewall).
pub(crate) fn remove(may_prompt: bool) {
    let exists = rule_exists();
    let admin = exists && is_admin();
    let result = match decide(exists, admin, may_prompt) {
        Action::Nothing => return,
        Action::Delete => netsh(&delete_arguments()),
        Action::DeleteElevated => delete_elevated(),
    };
    match result {
        Ok(true) => log::info!("Removed the firewall rule {RULE_NAME:?}"),
        Ok(false) => {
            log::warn!("Left the firewall rule {RULE_NAME:?} in place (no administrator rights)")
        }
        Err(error) => log::warn!("Could not remove the firewall rule {RULE_NAME:?}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_do_without_a_rule() {
        for admin in [false, true] {
            for prompt in [false, true] {
                assert_eq!(decide(false, admin, prompt), Action::Nothing);
            }
        }
    }

    #[test]
    fn administrators_delete_directly() {
        assert_eq!(decide(true, true, true), Action::Delete);
        assert_eq!(decide(true, true, false), Action::Delete);
    }

    #[test]
    fn interactive_users_get_one_prompt_and_silent_runs_none() {
        assert_eq!(decide(true, false, true), Action::DeleteElevated);
        assert_eq!(decide(true, false, false), Action::Delete);
    }

    #[test]
    fn commands_name_the_rule_the_app_creates() {
        assert_eq!(
            delete_arguments(),
            [
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                "name=Lanterna (trasmissione alla TV)"
            ]
        );
        assert_eq!(show_arguments()[2], "show");
        assert_eq!(
            delete_parameters(),
            "advfirewall firewall delete rule name=\"Lanterna (trasmissione alla TV)\""
        );
    }
}
